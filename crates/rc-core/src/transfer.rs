use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use flume::{Receiver, Sender};
use rc_vfs::{normalize_long_path, FileFlags, LocalFs};
use thiserror::Error;
use tokio::sync::Notify;
use uuid::Uuid;

const CHUNK_SIZE: usize = 1024 * 1024; // 1 MB streaming buffer

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    Copy,
    Move,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferStatus {
    Pending,
    Running,
    Paused,
    WaitingConflict,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone)]
pub struct TransferProgress {
    pub job_id: u64,
    pub kind: TransferKind,
    pub status: TransferStatus,
    pub current_file: Option<PathBuf>,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
    pub bytes_per_sec: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ConflictInfo {
    pub job_id: u64,
    pub source: PathBuf,
    pub destination: PathBuf,
    pub src_size: u64,
    pub dst_size: u64,
    pub src_modified: Option<SystemTime>,
    pub dst_modified: Option<SystemTime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictChoice {
    Overwrite,
    Skip,
    AutoRename,
    OverwriteIfNewer,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConflictDecision {
    pub choice: ConflictChoice,
    pub apply_to_all: bool,
}

#[derive(Debug, Clone)]
pub struct TransferJob {
    pub id: u64,
    pub kind: TransferKind,
    pub sources: Vec<PathBuf>,
    pub destination_dir: PathBuf,
}

#[derive(Debug, Error)]
pub enum TransferError {
    #[error("cannot copy or move directory into itself: {src} -> {dst}")]
    SelfContainment { src: PathBuf, dst: PathBuf },
    #[error("transfer cancelled")]
    Cancelled,
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

#[derive(Debug)]
pub enum TransferEvent {
    Progress(TransferProgress),
    Conflict {
        info: ConflictInfo,
        respond: Sender<ConflictDecision>,
    },
    Finished(TransferProgress),
}

#[derive(Debug, Clone)]
pub struct TransferControl {
    paused: Arc<AtomicBool>,
    cancelled: Arc<AtomicBool>,
    resume_notify: Arc<Notify>,
}

impl Default for TransferControl {
    fn default() -> Self {
        Self::new()
    }
}

impl TransferControl {
    pub fn new() -> Self {
        Self {
            paused: Arc::new(AtomicBool::new(false)),
            cancelled: Arc::new(AtomicBool::new(false)),
            resume_notify: Arc::new(Notify::new()),
        }
    }

    pub fn pause(&self) {
        self.paused.store(true, Ordering::SeqCst);
    }

    pub fn resume(&self) {
        self.paused.store(false, Ordering::SeqCst);
        self.resume_notify.notify_waiters();
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
        self.paused.store(false, Ordering::SeqCst);
        self.resume_notify.notify_waiters();
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn wait_if_paused_sync(&self) -> Result<(), TransferError> {
        while self.is_paused() {
            if self.is_cancelled() {
                return Err(TransferError::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        if self.is_cancelled() {
            return Err(TransferError::Cancelled);
        }
        Ok(())
    }
}

/// Async folder size calculator that skips symlinks and Windows cloud placeholders.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FolderSizeStats {
    pub bytes: u64,
    pub files: u64,
    pub dirs: u64,
}

pub async fn calculate_folder_size(root: PathBuf, cancel: Arc<AtomicBool>) -> u64 {
    tokio::task::spawn_blocking(move || folder_size_sync(&root, &cancel))
        .await
        .unwrap_or(0)
}

pub async fn calculate_items_size_with_progress<F>(
    paths: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
    mut on_progress: F,
) -> (FolderSizeStats, bool)
where
    F: FnMut(FolderSizeStats) + Send + 'static,
{
    tokio::task::spawn_blocking(move || {
        let mut stats = FolderSizeStats::default();
        let mut last_report = Instant::now();
        let cancelled = items_size_sync(
            &paths,
            &cancel,
            &mut stats,
            &mut last_report,
            &mut on_progress,
        );
        (stats, cancelled)
    })
    .await
    .unwrap_or((FolderSizeStats::default(), true))
}

fn folder_size_sync(root: &Path, cancel: &AtomicBool) -> u64 {
    let mut stats = FolderSizeStats::default();
    let mut last_report = Instant::now();
    let mut noop = |_s: FolderSizeStats| {};
    let _ = items_size_sync(
        &[root.to_path_buf()],
        cancel,
        &mut stats,
        &mut last_report,
        &mut noop,
    );
    stats.bytes
}

fn items_size_sync<F>(
    roots: &[PathBuf],
    cancel: &AtomicBool,
    stats: &mut FolderSizeStats,
    last_report: &mut Instant,
    on_progress: &mut F,
) -> bool
where
    F: FnMut(FolderSizeStats),
{
    let mut stack = Vec::new();
    let count_root_dirs = roots.len() > 1;
    for root in roots {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        match fs::symlink_metadata(root) {
            Ok(meta) => {
                let ft = meta.file_type();
                if rc_vfs::is_symlink_or_junction(&meta) {
                    continue;
                }
                if ft.is_dir() {
                    if count_root_dirs {
                        stats.dirs = stats.dirs.saturating_add(1);
                    }
                    stack.push(root.clone());
                } else {
                    stats.files = stats.files.saturating_add(1);
                    stats.bytes = stats.bytes.saturating_add(meta.len());
                }
            }
            Err(_) => continue,
        }
    }

    while let Some(dir) = stack.pop() {
        if cancel.load(Ordering::Relaxed) {
            return true;
        }
        let Ok(entries) = LocalFs::read_dir_sync(
            &dir,
            rc_vfs::ReadDirOptions {
                include_hidden: true,
            },
        ) else {
            continue;
        };
        for entry in entries {
            if cancel.load(Ordering::Relaxed) {
                return true;
            }
            if entry.flags.contains(FileFlags::SYMLINK)
                || entry.flags.contains(FileFlags::CLOUD_PLACEHOLDER)
            {
                continue;
            }
            if entry.is_dir() {
                stats.dirs = stats.dirs.saturating_add(1);
                stack.push(entry.path);
            } else {
                stats.files = stats.files.saturating_add(1);
                stats.bytes = stats.bytes.saturating_add(entry.size);
            }
            if last_report.elapsed().as_millis() >= 100 {
                *last_report = Instant::now();
                on_progress(*stats);
            }
        }
    }
    false
}

fn canonical_or_normalized(path: &Path) -> PathBuf {
    let norm = normalize_long_path(path);
    let mut missing = Vec::new();
    let mut cur = norm.as_path();
    let resolved = loop {
        if let Ok(c) = fs::canonicalize(cur) {
            break c;
        }
        if let Some(name) = cur.file_name() {
            missing.push(name.to_os_string());
        }
        match cur.parent() {
            Some(p) if p != cur => cur = p,
            _ => break norm.clone(),
        }
    };
    let mut out = resolved;
    for part in missing.into_iter().rev() {
        out.push(part);
    }
    #[cfg(windows)]
    {
        let s = out.to_string_lossy();
        let stripped = s
            .strip_prefix(r"\\?\UNC\")
            .map(|r| format!(r"\\{r}"))
            .or_else(|| s.strip_prefix(r"\\?\").map(str::to_string))
            .unwrap_or_else(|| s.into_owned());
        return PathBuf::from(stripped.to_lowercase());
    }
    #[cfg(not(windows))]
    {
        out
    }
}

fn is_same_path_entry(a: &Path, b: &Path, is_symlink: bool) -> bool {
    if is_symlink {
        let ap = a.parent().map(canonical_or_normalized);
        let bp = b.parent().map(canonical_or_normalized);
        let an = a.file_name().map(|n| n.to_string_lossy().into_owned());
        let bn = b.file_name().map(|n| n.to_string_lossy().into_owned());
        #[cfg(windows)]
        {
            return ap == bp && an.map(|s| s.to_lowercase()) == bn.map(|s| s.to_lowercase());
        }
        #[cfg(not(windows))]
        {
            return ap == bp && an == bn;
        }
    }
    canonical_or_normalized(a) == canonical_or_normalized(b)
}

fn is_same_path(a: &Path, b: &Path) -> bool {
    canonical_or_normalized(a) == canonical_or_normalized(b)
}

fn is_same_dir(src: &Path, dst_dir: &Path) -> bool {
    src.parent()
        .is_some_and(|parent| is_same_path(parent, dst_dir))
}

fn is_self_contained(src: &Path, dst_dir: &Path) -> bool {
    let src_canon = canonical_or_normalized(src);
    let dst_canon = canonical_or_normalized(dst_dir);
    dst_canon == src_canon || dst_canon.starts_with(&src_canon)
}

fn dest_entry_exists(path: &Path) -> bool {
    fs::symlink_metadata(normalize_long_path(path)).is_ok()
}

fn auto_rename_dest(dst: &Path, src_is_dir: bool) -> PathBuf {
    let parent = dst.parent().unwrap_or_else(|| Path::new("."));
    let name = dst
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (stem, ext) = rc_vfs::split_name_ext(&name, src_is_dir);
    for i in 1..=10_000 {
        let candidate = if ext.is_empty() {
            format!("{stem} ({i})")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        let path = parent.join(candidate);
        if !dest_entry_exists(&path) {
            return path;
        }
    }
    parent.join(format!("{name}_{}", Uuid::new_v4()))
}

#[derive(Debug, Default)]
pub struct TransferEngine;

impl TransferEngine {
    pub fn spawn_job(job: TransferJob, control: TransferControl) -> Receiver<TransferEvent> {
        let (tx, rx) = flume::unbounded();
        let job_id = job.id;
        let _ = std::thread::Builder::new()
            .name(format!("rc-transfer-{job_id}"))
            .spawn(move || {
                let final_progress = execute_job_sync(job, control, &tx);
                let _ = tx.send(TransferEvent::Finished(final_progress));
            });
        rx
    }
}

struct FileOp {
    src: PathBuf,
    dst: PathBuf,
    size: u64,
    is_dir: bool,
    is_symlink: bool,
}

fn collect_ops(
    kind: TransferKind,
    sources: &[PathBuf],
    dst_dir: &Path,
) -> Result<(Vec<FileOp>, u64), TransferError> {
    let mut ops = Vec::new();
    let mut total_bytes = 0u64;
    for src in sources {
        let same_dir = is_same_dir(src, dst_dir);
        if same_dir && kind == TransferKind::Move {
            continue;
        }
        let src_norm = normalize_long_path(src);
        let meta = fs::symlink_metadata(&src_norm).map_err(|source| TransferError::Io {
            path: src.clone(),
            source,
        })?;
        let name = src.file_name().ok_or_else(|| TransferError::Io {
            path: src.clone(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing file name"),
        })?;
        let mut target = dst_dir.join(name);
        if same_dir && kind == TransferKind::Copy && dest_entry_exists(&target) {
            target = auto_rename_dest(&target, meta.file_type().is_dir());
        }
        if meta.file_type().is_symlink() {
            ops.push(FileOp {
                src: src.clone(),
                dst: target,
                size: 0,
                is_dir: false,
                is_symlink: true,
            });
        } else if meta.file_type().is_dir() {
            if is_self_contained(src, dst_dir) {
                return Err(TransferError::SelfContainment {
                    src: src.clone(),
                    dst: target,
                });
            }
            walk_dir_ops(src, &target, &mut ops, &mut total_bytes)?;
        } else {
            let size = meta.len();
            total_bytes = total_bytes.saturating_add(size);
            ops.push(FileOp {
                src: src.clone(),
                dst: target,
                size,
                is_dir: false,
                is_symlink: false,
            });
        }
    }
    Ok((ops, total_bytes))
}

fn walk_dir_ops(
    src_dir: &Path,
    dst_dir: &Path,
    ops: &mut Vec<FileOp>,
    total_bytes: &mut u64,
) -> Result<(), TransferError> {
    ops.push(FileOp {
        src: src_dir.to_path_buf(),
        dst: dst_dir.to_path_buf(),
        size: 0,
        is_dir: true,
        is_symlink: false,
    });
    let rd = fs::read_dir(normalize_long_path(src_dir)).map_err(|source| TransferError::Io {
        path: src_dir.to_path_buf(),
        source,
    })?;
    for item in rd {
        let entry = item.map_err(|source| TransferError::Io {
            path: src_dir.to_path_buf(),
            source,
        })?;
        let child_src = entry.path();
        let child_dst = dst_dir.join(entry.file_name());
        let meta = fs::symlink_metadata(normalize_long_path(&child_src)).map_err(|source| {
            TransferError::Io {
                path: child_src.clone(),
                source,
            }
        })?;
        // Never follow directory symlinks during recursive copy/move.
        if meta.file_type().is_symlink() {
            ops.push(FileOp {
                src: child_src,
                dst: child_dst,
                size: 0,
                is_dir: false,
                is_symlink: true,
            });
        } else if meta.file_type().is_dir() {
            walk_dir_ops(&child_src, &child_dst, ops, total_bytes)?;
        } else {
            let size = meta.len();
            *total_bytes = total_bytes.saturating_add(size);
            ops.push(FileOp {
                src: child_src,
                dst: child_dst,
                size,
                is_dir: false,
                is_symlink: false,
            });
        }
    }
    Ok(())
}

fn execute_job_sync(
    job: TransferJob,
    control: TransferControl,
    tx: &Sender<TransferEvent>,
) -> TransferProgress {
    let start = Instant::now();
    let mut progress = TransferProgress {
        job_id: job.id,
        kind: job.kind,
        status: TransferStatus::Running,
        current_file: None,
        bytes_done: 0,
        bytes_total: 0,
        files_done: 0,
        files_total: 0,
        bytes_per_sec: 0,
        error: None,
    };

    // Fast path for Move: try O(1) rename per top-level item if target doesn't exist.
    if job.kind == TransferKind::Move {
        let mut remaining = Vec::new();
        for src in &job.sources {
            let name = match src.file_name() {
                Some(n) => n,
                None => continue,
            };
            let dst = job.destination_dir.join(name);
            let meta = fs::symlink_metadata(src);
            if let Ok(m) = &meta {
                if m.file_type().is_dir()
                    && !m.file_type().is_symlink()
                    && is_self_contained(src, &job.destination_dir)
                {
                    progress.status = TransferStatus::Failed;
                    progress.error = Some(
                        TransferError::SelfContainment {
                            src: src.clone(),
                            dst,
                        }
                        .to_string(),
                    );
                    return progress;
                }
            }
            let same_dir = is_same_dir(src, &job.destination_dir);
            if same_dir {
                continue;
            }
            if !dest_entry_exists(&dst)
                && fs::rename(normalize_long_path(src), normalize_long_path(&dst)).is_ok()
            {
                progress.files_done += 1;
                progress.files_total += 1;
            } else {
                remaining.push(src.clone());
            }
        }
        if remaining.is_empty() {
            progress.status = TransferStatus::Completed;
            return progress;
        }
        return run_stream_ops(
            job.id,
            job.kind,
            &remaining,
            &job.destination_dir,
            control,
            tx,
            progress,
            start,
        );
    }

    run_stream_ops(
        job.id,
        job.kind,
        &job.sources,
        &job.destination_dir,
        control,
        tx,
        progress,
        start,
    )
}

#[allow(clippy::too_many_arguments)]
fn run_stream_ops(
    job_id: u64,
    kind: TransferKind,
    sources: &[PathBuf],
    dst_dir: &Path,
    control: TransferControl,
    tx: &Sender<TransferEvent>,
    mut progress: TransferProgress,
    start: Instant,
) -> TransferProgress {
    let (ops, total_bytes) = match collect_ops(kind, sources, dst_dir) {
        Ok(v) => v,
        Err(e) => {
            progress.status = TransferStatus::Failed;
            progress.error = Some(e.to_string());
            return progress;
        }
    };
    progress.files_total += ops.iter().filter(|o| !o.is_dir).count();
    progress.bytes_total = total_bytes;
    let _ = tx.send(TransferEvent::Progress(progress.clone()));

    let mut sticky_choice: Option<ConflictChoice> = None;
    let mut moved_dirs: Vec<PathBuf> = Vec::new();
    let mut seen_src: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    let mut copy_buf = vec![0u8; CHUNK_SIZE];

    for op in &ops {
        if let Err(TransferError::Cancelled) = control.wait_if_paused_sync() {
            progress.status = TransferStatus::Cancelled;
            return progress;
        }
        if !op.is_dir && !seen_src.insert(canonical_or_normalized(&op.src)) {
            continue;
        }
        if op.is_dir {
            if let Err(source) = fs::create_dir_all(normalize_long_path(&op.dst)) {
                progress.status = TransferStatus::Failed;
                progress.error = Some(source.to_string());
                return progress;
            }
            if kind == TransferKind::Move {
                moved_dirs.push(op.src.clone());
            }
            continue;
        }

        progress.current_file = Some(op.src.clone());
        let mut target_dst = op.dst.clone();

        // Guard against ever overwriting/deleting the exact same source file.
        if is_same_path_entry(&op.src, &target_dst, op.is_symlink) {
            progress.files_done += 1;
            continue;
        }

        if dest_entry_exists(&target_dst) {
            let src_meta = fs::symlink_metadata(normalize_long_path(&op.src)).ok();
            let dst_meta = fs::symlink_metadata(normalize_long_path(&target_dst)).ok();
            let choice = if let Some(c) = sticky_choice {
                c
            } else {
                progress.status = TransferStatus::WaitingConflict;
                let _ = tx.send(TransferEvent::Progress(progress.clone()));
                let (resp_tx, resp_rx) = flume::bounded(1);
                let info = ConflictInfo {
                    job_id,
                    source: op.src.clone(),
                    destination: target_dst.clone(),
                    src_size: src_meta.as_ref().map(|m| m.len()).unwrap_or(op.size),
                    dst_size: dst_meta.as_ref().map(|m| m.len()).unwrap_or(0),
                    src_modified: src_meta.as_ref().and_then(|m| m.modified().ok()),
                    dst_modified: dst_meta.as_ref().and_then(|m| m.modified().ok()),
                };
                if tx
                    .send(TransferEvent::Conflict {
                        info,
                        respond: resp_tx,
                    })
                    .is_err()
                {
                    progress.status = TransferStatus::Cancelled;
                    return progress;
                }
                loop {
                    if control.is_cancelled() {
                        break ConflictChoice::Cancel;
                    }
                    match resp_rx.recv_timeout(Duration::from_millis(120)) {
                        Ok(decision) => {
                            if decision.apply_to_all {
                                sticky_choice = Some(decision.choice);
                            }
                            break decision.choice;
                        }
                        Err(flume::RecvTimeoutError::Timeout) => continue,
                        Err(flume::RecvTimeoutError::Disconnected) => {
                            break ConflictChoice::Cancel;
                        }
                    }
                }
            };
            progress.status = TransferStatus::Running;
            match choice {
                ConflictChoice::Skip => {
                    progress.files_done += 1;
                    continue;
                }
                ConflictChoice::OverwriteIfNewer => {
                    let sm = src_meta.and_then(|m| m.modified().ok());
                    let dm = dst_meta.and_then(|m| m.modified().ok());
                    // Treat missing timestamps conservatively (overwrite), and allow 2s FAT32 rounding.
                    if let (Some(s), Some(d)) = (sm, dm) {
                        let s_newer = s
                            .duration_since(d)
                            .map(|dur| dur > Duration::from_secs(2))
                            .unwrap_or(false);
                        if !s_newer {
                            progress.files_done += 1;
                            continue;
                        }
                    }
                }
                ConflictChoice::AutoRename => {
                    target_dst = auto_rename_dest(&target_dst, op.is_dir);
                }
                ConflictChoice::Overwrite => {}
                ConflictChoice::Cancel => {
                    progress.status = TransferStatus::Cancelled;
                    return progress;
                }
            }
        }

        if let Some(parent) = target_dst.parent() {
            if let Err(source) = fs::create_dir_all(normalize_long_path(parent)) {
                progress.status = TransferStatus::Failed;
                progress.error = Some(source.to_string());
                return progress;
            }
        }

        let copy_res = if op.is_symlink {
            copy_symlink(&op.src, &target_dst)
        } else {
            stream_copy_file(
                &op.src,
                &target_dst,
                &control,
                &mut progress,
                start,
                tx,
                &mut copy_buf,
            )
        };

        match copy_res {
            Ok(()) => {
                if kind == TransferKind::Move {
                    let src_norm = normalize_long_path(&op.src);
                    let rm_res = if op.is_symlink {
                        remove_symlink_path(&src_norm)
                    } else {
                        clear_readonly_if_windows(&src_norm);
                        fs::remove_file(&src_norm)
                    };
                    if let Err(source) = rm_res {
                        progress.status = TransferStatus::Failed;
                        progress.error = Some(source.to_string());
                        return progress;
                    }
                }
                progress.files_done += 1;
                let _ = tx.send(TransferEvent::Progress(progress.clone()));
            }
            Err(TransferError::Cancelled) => {
                progress.status = TransferStatus::Cancelled;
                return progress;
            }
            Err(e) => {
                progress.status = TransferStatus::Failed;
                progress.error = Some(e.to_string());
                return progress;
            }
        }
    }

    // Only remove source directories that are completely empty (never `remove_dir_all`!).
    // Any skipped, failed, or newly-created files inside source dirs are strictly preserved.
    if kind == TransferKind::Move {
        moved_dirs.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
        for dir in moved_dirs {
            let _ = fs::remove_dir(normalize_long_path(&dir));
        }
    }

    progress.status = TransferStatus::Completed;
    progress
}

fn clear_readonly_if_windows(path: &Path) {
    #[cfg(windows)]
    {
        if let Ok(meta) = fs::symlink_metadata(path) {
            let mut perms = meta.permissions();
            if perms.readonly() {
                perms.set_readonly(false);
                let _ = fs::set_permissions(path, perms);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = path;
    }
}

fn remove_symlink_path(path: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
        let is_dir_link = fs::symlink_metadata(path)
            .map(|m| (m.file_attributes() & FILE_ATTRIBUTE_DIRECTORY) != 0)
            .unwrap_or(false);
        if is_dir_link {
            fs::remove_dir(path)
        } else {
            fs::remove_file(path)
        }
    }
    #[cfg(not(windows))]
    {
        fs::remove_file(path)
    }
}

fn copy_symlink(src: &Path, dst: &Path) -> Result<(), TransferError> {
    let src_norm = normalize_long_path(src);
    let dst_norm = normalize_long_path(dst);
    let link_target = fs::read_link(&src_norm).map_err(|source| TransferError::Io {
        path: src.to_path_buf(),
        source,
    })?;
    // Create symlink at a temp sibling first so an existing destination is never deleted on failure.
    let tmp_link = dst_norm
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(format!(".rc_lnk_{}", Uuid::new_v4()));
    #[cfg(unix)]
    let create_res = std::os::unix::fs::symlink(&link_target, &tmp_link);
    #[cfg(windows)]
    let create_res = {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
        let is_dir_link = fs::symlink_metadata(&src_norm)
            .map(|m| (m.file_attributes() & FILE_ATTRIBUTE_DIRECTORY) != 0)
            .unwrap_or(false);
        if is_dir_link {
            std::os::windows::fs::symlink_dir(&link_target, &tmp_link)
        } else {
            std::os::windows::fs::symlink_file(&link_target, &tmp_link)
        }
    };
    create_res.map_err(|source| TransferError::Io {
        path: dst.to_path_buf(),
        source,
    })?;

    if let Err(first_err) = fs::rename(&tmp_link, &dst_norm) {
        if let Ok(dmeta) = fs::symlink_metadata(&dst_norm) {
            if dmeta.file_type().is_dir() && !dmeta.file_type().is_symlink() {
                let _ = remove_symlink_path(&tmp_link);
                return Err(TransferError::Io {
                    path: dst.to_path_buf(),
                    source: first_err,
                });
            }
            let bak_link = dst_norm
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(format!(".rc_bak_{}", Uuid::new_v4()));
            if fs::rename(&dst_norm, &bak_link).is_err() {
                let _ = remove_symlink_path(&tmp_link);
                return Err(TransferError::Io {
                    path: dst.to_path_buf(),
                    source: first_err,
                });
            }
            if let Err(source) = fs::rename(&tmp_link, &dst_norm) {
                let _ = fs::rename(&bak_link, &dst_norm);
                let _ = remove_symlink_path(&tmp_link);
                return Err(TransferError::Io {
                    path: dst.to_path_buf(),
                    source,
                });
            }
            clear_readonly_if_windows(&bak_link);
            let _ = remove_symlink_path(&bak_link);
        } else {
            let _ = remove_symlink_path(&tmp_link);
            return Err(TransferError::Io {
                path: dst.to_path_buf(),
                source: first_err,
            });
        }
    }
    Ok(())
}

fn stream_copy_file(
    src: &Path,
    dst: &Path,
    control: &TransferControl,
    progress: &mut TransferProgress,
    start: Instant,
    tx: &Sender<TransferEvent>,
    buf: &mut [u8],
) -> Result<(), TransferError> {
    let src_norm = normalize_long_path(src);
    let dst_norm = normalize_long_path(dst);
    // Refuse replacing an existing directory with a file (never strand it as `.rc_bak_*`).
    if let Ok(dmeta) = fs::symlink_metadata(&dst_norm) {
        if dmeta.file_type().is_dir() && !dmeta.file_type().is_symlink() {
            return Err(TransferError::Io {
                path: dst.to_path_buf(),
                source: std::io::Error::new(
                    std::io::ErrorKind::IsADirectory,
                    "cannot overwrite a directory with a file",
                ),
            });
        }
    }
    let src_meta = fs::symlink_metadata(&src_norm).map_err(|source| TransferError::Io {
        path: src.to_path_buf(),
        source,
    })?;
    let mtime = src_meta.modified().ok();
    let src_perms = src_meta.permissions();

    let tmp_name = format!(".rc_part_{}", Uuid::new_v4());
    let tmp_path = dst_norm
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .join(tmp_name);

    let result = (|| -> Result<(), TransferError> {
        let mut reader = File::open(&src_norm).map_err(|source| TransferError::Io {
            path: src.to_path_buf(),
            source,
        })?;
        let mut writer = File::create(&tmp_path).map_err(|source| TransferError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        let mut last_emit = Instant::now();

        loop {
            control.wait_if_paused_sync()?;
            let n = reader.read(buf).map_err(|source| TransferError::Io {
                path: src.to_path_buf(),
                source,
            })?;
            if n == 0 {
                break;
            }
            writer
                .write_all(&buf[..n])
                .map_err(|source| TransferError::Io {
                    path: tmp_path.clone(),
                    source,
                })?;
            progress.bytes_done = progress.bytes_done.saturating_add(n as u64);
            let elapsed = start.elapsed().as_secs_f64().max(0.001);
            progress.bytes_per_sec = (progress.bytes_done as f64 / elapsed) as u64;
            if last_emit.elapsed().as_millis() >= 60 {
                let _ = tx.send(TransferEvent::Progress(progress.clone()));
                last_emit = Instant::now();
            }
        }
        writer.sync_all().map_err(|source| TransferError::Io {
            path: tmp_path.clone(),
            source,
        })?;
        drop(writer);

        if let Some(mt) = mtime {
            if let Ok(f) = fs::OpenOptions::new().write(true).open(&tmp_path) {
                let _ = f.set_modified(mt);
            }
        }
        #[cfg(unix)]
        {
            let _ = fs::set_permissions(&tmp_path, src_perms);
        }

        if let Err(first_err) = fs::rename(&tmp_path, &dst_norm) {
            if dest_entry_exists(&dst_norm) {
                // Safe backup swap: never delete the existing destination before the replacement succeeds.
                let bak_name = format!(".rc_bak_{}", Uuid::new_v4());
                let bak_path = dst_norm
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join(bak_name);
                fs::rename(&dst_norm, &bak_path).map_err(|_| TransferError::Io {
                    path: dst.to_path_buf(),
                    source: first_err,
                })?;
                if let Err(source) = fs::rename(&tmp_path, &dst_norm) {
                    let _ = fs::rename(&bak_path, &dst_norm);
                    return Err(TransferError::Io {
                        path: dst.to_path_buf(),
                        source,
                    });
                }
                clear_readonly_if_windows(&bak_path);
                let _ = fs::remove_file(&bak_path);
            } else {
                return Err(TransferError::Io {
                    path: dst.to_path_buf(),
                    source: first_err,
                });
            }
        }
        #[cfg(windows)]
        {
            if src_perms.readonly() {
                let _ = fs::set_permissions(&dst_norm, src_perms);
            }
        }
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn streaming_copy_and_self_containment_guard() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        let dst_dir = tmp.path().join("dst");
        fs::create_dir_all(src_dir.join("sub")).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();
        fs::write(src_dir.join("a.bin"), vec![42u8; 2048]).unwrap();

        let rx = TransferEngine::spawn_job(
            TransferJob {
                id: 1,
                kind: TransferKind::Copy,
                sources: vec![src_dir.clone()],
                destination_dir: dst_dir.clone(),
            },
            TransferControl::new(),
        );
        let mut finished = None;
        while let Ok(ev) = rx.recv() {
            if let TransferEvent::Finished(p) = ev {
                finished = Some(p);
                break;
            }
        }
        assert_eq!(finished.unwrap().status, TransferStatus::Completed);
        assert_eq!(fs::read(dst_dir.join("src/a.bin")).unwrap().len(), 2048);

        // Self-containment must fail cleanly.
        let rx2 = TransferEngine::spawn_job(
            TransferJob {
                id: 2,
                kind: TransferKind::Copy,
                sources: vec![src_dir.clone()],
                destination_dir: src_dir.join("sub"),
            },
            TransferControl::new(),
        );
        let mut failed = None;
        while let Ok(ev) = rx2.recv() {
            if let TransferEvent::Finished(p) = ev {
                failed = Some(p);
                break;
            }
        }
        assert_eq!(failed.unwrap().status, TransferStatus::Failed);
    }

    #[tokio::test]
    async fn conflict_resolution_overwrite_and_autorename() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("a.txt");
        let dst_dir = tmp.path().join("dst");
        fs::create_dir_all(&dst_dir).unwrap();
        fs::write(&src, b"new").unwrap();
        fs::write(dst_dir.join("a.txt"), b"old").unwrap();

        let rx = TransferEngine::spawn_job(
            TransferJob {
                id: 3,
                kind: TransferKind::Copy,
                sources: vec![src],
                destination_dir: dst_dir.clone(),
            },
            TransferControl::new(),
        );
        while let Ok(ev) = rx.recv() {
            match ev {
                TransferEvent::Conflict { respond, .. } => {
                    respond
                        .send(ConflictDecision {
                            choice: ConflictChoice::AutoRename,
                            apply_to_all: true,
                        })
                        .unwrap();
                }
                TransferEvent::Finished(p) => {
                    assert_eq!(p.status, TransferStatus::Completed);
                    break;
                }
                TransferEvent::Progress(_) => {}
            }
        }
        assert_eq!(fs::read(dst_dir.join("a.txt")).unwrap(), b"old");
        assert_eq!(fs::read(dst_dir.join("a (1).txt")).unwrap(), b"new");
    }

    #[tokio::test]
    async fn cancelled_transfer_leaves_no_partial_file() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("file.bin");
        let dst_dir = tmp.path().join("dst");
        fs::create_dir_all(&dst_dir).unwrap();
        fs::write(&src, vec![7u8; 4096]).unwrap();
        let ctrl = TransferControl::new();
        ctrl.cancel();
        let rx = TransferEngine::spawn_job(
            TransferJob {
                id: 4,
                kind: TransferKind::Copy,
                sources: vec![src],
                destination_dir: dst_dir.clone(),
            },
            ctrl,
        );
        while let Ok(ev) = rx.recv() {
            if let TransferEvent::Finished(p) = ev {
                assert_eq!(p.status, TransferStatus::Cancelled);
                break;
            }
        }
        assert_eq!(fs::read_dir(&dst_dir).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn folder_size_skips_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("root");
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(root.join("local.bin"), vec![0u8; 100]).unwrap();
        fs::write(outside.join("big.bin"), vec![0u8; 10_000]).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("link")).unwrap();

        let size = calculate_folder_size(root, Arc::new(AtomicBool::new(false))).await;
        assert_eq!(size, 100);
    }

    #[test]
    fn move_dir_with_skip_preserves_skipped_source_files() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src_root");
        let dst_dir = tmp.path().join("dst_root");
        fs::create_dir_all(src_dir.join("folder")).unwrap();
        fs::create_dir_all(dst_dir.join("folder")).unwrap();
        fs::write(src_dir.join("folder/keep.txt"), b"source-keep").unwrap();
        fs::write(src_dir.join("folder/move_me.txt"), b"moved").unwrap();
        fs::write(dst_dir.join("folder/keep.txt"), b"existing-dst").unwrap();

        let rx = TransferEngine::spawn_job(
            TransferJob {
                id: 99,
                kind: TransferKind::Move,
                sources: vec![src_dir.join("folder")],
                destination_dir: dst_dir.clone(),
            },
            TransferControl::new(),
        );
        for ev in rx {
            match ev {
                TransferEvent::Conflict { respond, .. } => {
                    let _ = respond.send(ConflictDecision {
                        choice: ConflictChoice::Skip,
                        apply_to_all: false,
                    });
                }
                TransferEvent::Finished(p) => {
                    assert_eq!(p.status, TransferStatus::Completed);
                    break;
                }
                TransferEvent::Progress(_) => {}
            }
        }
        // Skipped source file MUST still exist and destination MUST remain intact.
        assert_eq!(
            fs::read(src_dir.join("folder/keep.txt")).unwrap(),
            b"source-keep"
        );
        assert_eq!(
            fs::read(dst_dir.join("folder/keep.txt")).unwrap(),
            b"existing-dst"
        );
        assert_eq!(
            fs::read(dst_dir.join("folder/move_me.txt")).unwrap(),
            b"moved"
        );
        assert!(!src_dir.join("folder/move_me.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn copy_preserves_symlinks_without_dereferencing() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        let dst_dir = tmp.path().join("dst");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();
        let real_file = src_dir.join("real.txt");
        fs::write(&real_file, b"real").unwrap();
        std::os::unix::fs::symlink(&real_file, src_dir.join("link.txt")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("missing"), src_dir.join("broken")).unwrap();

        let rx = TransferEngine::spawn_job(
            TransferJob {
                id: 100,
                kind: TransferKind::Copy,
                sources: vec![src_dir.join("link.txt"), src_dir.join("broken")],
                destination_dir: dst_dir.clone(),
            },
            TransferControl::new(),
        );
        for ev in rx {
            if let TransferEvent::Finished(p) = ev {
                assert_eq!(p.status, TransferStatus::Completed);
                break;
            }
        }
        assert!(fs::symlink_metadata(dst_dir.join("link.txt"))
            .unwrap()
            .file_type()
            .is_symlink());
        assert!(fs::symlink_metadata(dst_dir.join("broken"))
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[tokio::test]
    async fn calculate_items_size_counts_files_and_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let dir_a = tmp.path().join("a");
        let nested = dir_a.join("sub");
        let file_b = tmp.path().join("b.bin");
        fs::create_dir_all(&nested).unwrap();
        fs::write(dir_a.join("one.bin"), vec![0u8; 40]).unwrap();
        fs::write(nested.join("two.bin"), vec![0u8; 60]).unwrap();
        fs::write(&file_b, vec![0u8; 25]).unwrap();

        let (single, cancelled) = calculate_items_size_with_progress(
            vec![dir_a.clone()],
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await;
        assert!(!cancelled);
        assert_eq!(single.bytes, 100);
        assert_eq!(single.files, 2);
        assert_eq!(single.dirs, 1);

        let (multi, cancelled) = calculate_items_size_with_progress(
            vec![dir_a, file_b],
            Arc::new(AtomicBool::new(false)),
            |_| {},
        )
        .await;
        assert!(!cancelled);
        assert_eq!(multi.bytes, 125);
        assert_eq!(multi.files, 3);
        assert_eq!(multi.dirs, 2);
    }

    #[test]
    fn spawn_job_works_without_tokio_reactor() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("src");
        let dst_dir = tmp.path().join("dst");
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();
        let f = src_dir.join("drag.txt");
        fs::write(&f, b"hello drag").unwrap();

        // Copy directly on a plain thread (no tokio runtime) — must never panic!
        let rx = TransferEngine::spawn_job(
            TransferJob {
                id: 10,
                kind: TransferKind::Copy,
                sources: vec![f.clone()],
                destination_dir: dst_dir.clone(),
            },
            TransferControl::new(),
        );
        let mut ok = false;
        while let Ok(ev) = rx.recv() {
            if let TransferEvent::Finished(p) = ev {
                assert_eq!(p.status, TransferStatus::Completed);
                ok = true;
                break;
            }
        }
        assert!(ok);
        assert_eq!(fs::read(dst_dir.join("drag.txt")).unwrap(), b"hello drag");

        // Same-dir copy auto-renames without overwriting or failing.
        let rx_same = TransferEngine::spawn_job(
            TransferJob {
                id: 11,
                kind: TransferKind::Copy,
                sources: vec![f.clone()],
                destination_dir: src_dir.clone(),
            },
            TransferControl::new(),
        );
        while let Ok(ev) = rx_same.recv() {
            if let TransferEvent::Finished(p) = ev {
                assert_eq!(p.status, TransferStatus::Completed);
                break;
            }
        }
        assert!(src_dir.join("drag (1).txt").exists());
    }
}
