use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use thiserror::Error;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

const STREAM_CHUNK: usize = 256 * 1024;

#[derive(Debug, Error)]
pub enum ArchiveError {
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("ZIP error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("no items selected")]
    EmptySelection,
    #[error("unsupported archive format: {0}")]
    UnsupportedFormat(String),
    #[error("external extractor not found (install 7-Zip / tar to extract this format)")]
    ToolNotFound,
    #[error("archive command failed: {0}")]
    CommandFailed(String),
    #[error("archive operation cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    SevenZipOrRar,
}

#[derive(Debug, Clone)]
pub struct ArchiveProgress {
    pub is_compress: bool,
    pub archive_name: String,
    pub current_file: String,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
    pub indeterminate: bool,
}

/// Detect whether `path` is a supported archive format based on extension.
pub fn detect_archive_format(path: &Path) -> Option<ArchiveFormat> {
    let name = path.file_name()?.to_string_lossy().to_ascii_lowercase();
    if name.ends_with(".zip") {
        return Some(ArchiveFormat::Zip);
    }
    if name.ends_with(".tar.gz")
        || name.ends_with(".tgz")
        || name.ends_with(".tar.bz2")
        || name.ends_with(".tbz2")
        || name.ends_with(".tar.xz")
        || name.ends_with(".txz")
        || name.ends_with(".tar")
    {
        return Some(ArchiveFormat::Tar);
    }
    if name.ends_with(".7z") || name.ends_with(".rar") {
        return Some(ArchiveFormat::SevenZipOrRar);
    }
    None
}

/// Return a clean base name for an archive (e.g. `foo.tar.gz` -> `foo`, `bar.zip` -> `bar`).
pub fn archive_stem(path: &Path) -> String {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "extracted".to_string());
    let lower = name.to_ascii_lowercase();
    for suffix in [
        ".tar.gz", ".tar.bz2", ".tar.xz", ".tgz", ".tbz2", ".txz", ".zip", ".tar", ".7z", ".rar",
    ] {
        if lower.ends_with(suffix) && name.len() > suffix.len() {
            return name[..name.len() - suffix.len()].to_string();
        }
    }
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "extracted".to_string())
}

fn unique_zip_path(parent: &Path, base_stem: &str) -> PathBuf {
    let candidate = parent.join(format!("{base_stem}.zip"));
    if !candidate.exists() {
        return candidate;
    }
    for n in 1..=9999 {
        let alt = parent.join(format!("{base_stem} ({n}).zip"));
        if !alt.exists() {
            return alt;
        }
    }
    parent.join(format!("{base_stem}_{}.zip", uuid::Uuid::new_v4().simple()))
}

/// Determine the output `.zip` path for compressing `sources` inside `dst_dir`.
pub fn default_zip_output_path(sources: &[PathBuf], dst_dir: &Path) -> PathBuf {
    let base_stem = if sources.len() == 1 {
        let item = &sources[0];
        if item.is_dir() {
            item.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "archive".to_string())
        } else {
            item.file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "archive".to_string())
        }
    } else {
        dst_dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "archive".to_string())
    };
    unique_zip_path(dst_dir, &base_stem)
}

fn scan_sources(sources: &[PathBuf]) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    for src in sources {
        let Ok(meta) = fs::symlink_metadata(src) else {
            continue;
        };
        if rc_vfs::is_symlink_or_junction(&meta) {
            continue;
        }
        if meta.file_type().is_dir() {
            for entry in WalkDir::new(src).follow_links(false).into_iter().flatten() {
                if entry.file_type().is_file() {
                    files += 1;
                    if let Ok(m) = entry.metadata() {
                        bytes = bytes.saturating_add(m.len());
                    }
                }
            }
        } else if meta.file_type().is_file() {
            files += 1;
            bytes = bytes.saturating_add(meta.len());
        }
    }
    (files, bytes)
}

const MAX_ZIP_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_ZIP_TOTAL_BYTES: u64 = 16 * 1024 * 1024 * 1024;

fn disambiguate_zip_entry(name: &str, used: &mut std::collections::HashSet<String>) -> String {
    if used.insert(name.to_string()) {
        return name.to_string();
    }
    let (stem, ext) = rc_vfs::split_name_ext(name, false);
    for i in 1..=10_000 {
        let candidate = if ext.is_empty() {
            format!("{stem} ({i})")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    let fallback = format!("{name}_{}", uuid::Uuid::new_v4().simple());
    used.insert(fallback.clone());
    fallback
}

fn copy_stream_with_progress<R: Read, W: Write, F>(
    reader: &mut R,
    writer: &mut W,
    cancel: &AtomicBool,
    bytes_done: &mut u64,
    last_emit: &mut Instant,
    mut emit: F,
) -> Result<(), ArchiveError>
where
    F: FnMut(u64),
{
    let mut buf = vec![0u8; STREAM_CHUNK];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(ArchiveError::Cancelled);
        }
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
        *bytes_done = bytes_done.saturating_add(n as u64);
        if last_emit.elapsed().as_millis() >= 60 {
            *last_emit = Instant::now();
            emit(*bytes_done);
        }
    }
    Ok(())
}

/// Compress `sources` (files and/or directories) into a single UTF-8 `.zip` archive.
pub fn compress_to_zip(sources: &[PathBuf], out_zip: &Path) -> Result<PathBuf, ArchiveError> {
    compress_to_zip_with_progress(sources, out_zip, &Arc::new(AtomicBool::new(false)), |_| {})
}

/// Compress `sources` to `out_zip` with streaming progress callbacks and cancellation support.
/// Deletes the partial `.zip` file if cancelled or if an error occurs.
pub fn compress_to_zip_with_progress<F>(
    sources: &[PathBuf],
    out_zip: &Path,
    cancel: &Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<PathBuf, ArchiveError>
where
    F: FnMut(ArchiveProgress),
{
    if sources.is_empty() {
        return Err(ArchiveError::EmptySelection);
    }
    let archive_name = out_zip
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let (files_total, bytes_total) = scan_sources(sources);
    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    let mut last_emit = Instant::now();

    on_progress(ArchiveProgress {
        is_compress: true,
        archive_name: archive_name.clone(),
        current_file: String::new(),
        bytes_done: 0,
        bytes_total,
        files_done: 0,
        files_total,
        indeterminate: false,
    });

    let parent_dir = out_zip.parent().unwrap_or_else(|| Path::new("."));
    let tmp_zip = parent_dir.join(format!(".rc_zip_{}.tmp", uuid::Uuid::new_v4().simple()));
    let out_canon = fs::canonicalize(out_zip).ok();

    let res = (|| -> Result<(), ArchiveError> {
        let file = File::create(&tmp_zip)?;
        let tmp_canon = fs::canonicalize(&tmp_zip).ok();
        let mut writer = ZipWriter::new(file);
        // Enable ZIP64 (`large_file(true)`) so >= 4 GiB files compress cleanly.
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .large_file(true);

        let mut used_names = std::collections::HashSet::new();
        for src in sources {
            if cancel.load(Ordering::Relaxed) {
                return Err(ArchiveError::Cancelled);
            }
            let Ok(src_meta) = fs::symlink_metadata(rc_vfs::normalize_long_path(src)) else {
                continue;
            };
            // Never follow top-level symlinks or Windows junctions into unrelated trees.
            if rc_vfs::is_symlink_or_junction(&src_meta) {
                continue;
            }
            if src_meta.file_type().is_dir() {
                let root_parent = src.parent().unwrap_or(src);
                for entry in WalkDir::new(src).follow_links(false) {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(ArchiveError::Cancelled);
                    }
                    let entry = match entry {
                        Ok(e) => e,
                        Err(_) => continue,
                    };
                    let path = entry.path();
                    // Guard against self-inclusion when `out_zip` lives inside a source folder.
                    if let Ok(p_canon) = fs::canonicalize(path) {
                        if tmp_canon.as_ref() == Some(&p_canon)
                            || out_canon.as_ref() == Some(&p_canon)
                        {
                            continue;
                        }
                    }
                    let Ok(rel) = path.strip_prefix(root_parent) else {
                        continue;
                    };
                    let rel_str = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/");
                    if rel_str.is_empty() || entry.file_type().is_symlink() {
                        continue;
                    }
                    if entry.file_type().is_dir() {
                        let dir_name = if rel_str.ends_with('/') {
                            rel_str
                        } else {
                            format!("{rel_str}/")
                        };
                        if used_names.insert(dir_name.clone()) {
                            writer.add_directory(dir_name, options)?;
                        }
                    } else if entry.file_type().is_file() {
                        let cur_name = path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        let entry_name = disambiguate_zip_entry(&rel_str, &mut used_names);
                        writer.start_file(entry_name, options)?;
                        let mut src_file = File::open(rc_vfs::normalize_long_path(path))?;
                        copy_stream_with_progress(
                            &mut src_file,
                            &mut writer,
                            cancel,
                            &mut bytes_done,
                            &mut last_emit,
                            |bd| {
                                on_progress(ArchiveProgress {
                                    is_compress: true,
                                    archive_name: archive_name.clone(),
                                    current_file: cur_name.clone(),
                                    bytes_done: bd,
                                    bytes_total,
                                    files_done,
                                    files_total,
                                    indeterminate: false,
                                });
                            },
                        )?;
                        files_done += 1;
                    }
                }
            } else if src_meta.file_type().is_file() {
                if let Ok(p_canon) = fs::canonicalize(src) {
                    if tmp_canon.as_ref() == Some(&p_canon) || out_canon.as_ref() == Some(&p_canon)
                    {
                        continue;
                    }
                }
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".to_string());
                let entry_name = disambiguate_zip_entry(&name, &mut used_names);
                writer.start_file(entry_name, options)?;
                let mut src_file = File::open(rc_vfs::normalize_long_path(src))?;
                copy_stream_with_progress(
                    &mut src_file,
                    &mut writer,
                    cancel,
                    &mut bytes_done,
                    &mut last_emit,
                    |bd| {
                        on_progress(ArchiveProgress {
                            is_compress: true,
                            archive_name: archive_name.clone(),
                            current_file: name.clone(),
                            bytes_done: bd,
                            bytes_total,
                            files_done,
                            files_total,
                            indeterminate: false,
                        });
                    },
                )?;
                files_done += 1;
            }
        }
        writer.finish()?;
        Ok(())
    })();

    if let Err(err) = res {
        let _ = fs::remove_file(&tmp_zip);
        return Err(err);
    }

    // Atomically move finished archive into place without ever wiping an existing archive on failure.
    if let Err(first_err) = fs::rename(&tmp_zip, out_zip) {
        if let Ok(ometa) = fs::symlink_metadata(out_zip) {
            if ometa.file_type().is_dir() && !ometa.file_type().is_symlink() {
                let _ = fs::remove_file(&tmp_zip);
                return Err(ArchiveError::Io(first_err));
            }
            let bak = parent_dir.join(format!(".rc_zip_bak_{}", uuid::Uuid::new_v4().simple()));
            if fs::rename(out_zip, &bak).is_err() {
                let _ = fs::remove_file(&tmp_zip);
                return Err(ArchiveError::Io(first_err));
            }
            if let Err(err) = fs::rename(&tmp_zip, out_zip) {
                let _ = fs::rename(&bak, out_zip);
                let _ = fs::remove_file(&tmp_zip);
                return Err(ArchiveError::Io(err));
            }
            #[cfg(windows)]
            if let Ok(bm) = fs::symlink_metadata(&bak) {
                let mut p = bm.permissions();
                if p.readonly() {
                    p.set_readonly(false);
                    let _ = fs::set_permissions(&bak, p);
                }
            }
            let _ = fs::remove_file(&bak);
        } else {
            let _ = fs::remove_file(&tmp_zip);
            return Err(ArchiveError::Io(first_err));
        }
    }

    on_progress(ArchiveProgress {
        is_compress: true,
        archive_name,
        current_file: String::new(),
        bytes_done: bytes_total.max(bytes_done),
        bytes_total: bytes_total.max(bytes_done),
        files_done,
        files_total,
        indeterminate: false,
    });
    Ok(out_zip.to_path_buf())
}

/// Extract an archive into `dst_dir` (pure Rust for `.zip` with Zip-Slip protection;
/// system `tar` / `7z` for other archive formats).
pub fn extract_archive(archive_path: &Path, dst_dir: &Path) -> Result<PathBuf, ArchiveError> {
    extract_archive_with_progress(
        archive_path,
        dst_dir,
        &Arc::new(AtomicBool::new(false)),
        |_| {},
    )
}

/// Extract an archive into `dst_dir` with progress callbacks and cancellation support.
pub fn extract_archive_with_progress<F>(
    archive_path: &Path,
    dst_dir: &Path,
    cancel: &Arc<AtomicBool>,
    mut on_progress: F,
) -> Result<PathBuf, ArchiveError>
where
    F: FnMut(ArchiveProgress),
{
    let format = detect_archive_format(archive_path)
        .ok_or_else(|| ArchiveError::UnsupportedFormat(archive_path.display().to_string()))?;
    fs::create_dir_all(dst_dir)?;

    let archive_name = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    match format {
        ArchiveFormat::Zip => extract_zip_with_progress(
            archive_path,
            dst_dir,
            &archive_name,
            cancel,
            &mut on_progress,
        )?,
        ArchiveFormat::Tar => {
            on_progress(ArchiveProgress {
                is_compress: false,
                archive_name: archive_name.clone(),
                current_file: archive_name,
                bytes_done: 0,
                bytes_total: 0,
                files_done: 0,
                files_total: 0,
                indeterminate: true,
            });
            extract_with_tar(archive_path, dst_dir, cancel)?;
        }
        ArchiveFormat::SevenZipOrRar => {
            on_progress(ArchiveProgress {
                is_compress: false,
                archive_name: archive_name.clone(),
                current_file: archive_name,
                bytes_done: 0,
                bytes_total: 0,
                files_done: 0,
                files_total: 0,
                indeterminate: true,
            });
            extract_with_7z(archive_path, dst_dir, cancel)?;
        }
    }
    Ok(dst_dir.to_path_buf())
}

fn extract_zip_with_progress<F>(
    archive_path: &Path,
    dst_dir: &Path,
    archive_name: &str,
    cancel: &AtomicBool,
    on_progress: &mut F,
) -> Result<(), ArchiveError>
where
    F: FnMut(ArchiveProgress),
{
    let file = File::open(archive_path)?;
    let mut archive = ZipArchive::new(file)?;
    let total_entries = archive.len();
    let mut files_total = 0usize;
    let mut bytes_total = 0u64;
    for i in 0..total_entries {
        if let Ok(entry) = archive.by_index_raw(i) {
            if !entry.is_dir() {
                files_total += 1;
                bytes_total = bytes_total.saturating_add(entry.size());
            }
        }
    }

    let mut files_done = 0usize;
    let mut bytes_done = 0u64;
    let mut last_emit = Instant::now();
    on_progress(ArchiveProgress {
        is_compress: false,
        archive_name: archive_name.to_string(),
        current_file: String::new(),
        bytes_done: 0,
        bytes_total,
        files_done: 0,
        files_total,
        indeterminate: false,
    });

    for i in 0..total_entries {
        if cancel.load(Ordering::Relaxed) {
            return Err(ArchiveError::Cancelled);
        }
        let mut entry = archive.by_index(i)?;
        // `enclosed_name` guards against lexical Zip-Slip (`..` / absolute paths).
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        // Reject paths traversing pre-existing symlinks inside `dst_dir`.
        let mut check_path = dst_dir.to_path_buf();
        let mut symlink_blocked = false;
        for comp in rel_path.components() {
            check_path.push(comp);
            if let Ok(m) = fs::symlink_metadata(rc_vfs::normalize_long_path(&check_path)) {
                if rc_vfs::is_symlink_or_junction(&m) {
                    symlink_blocked = true;
                    break;
                }
            }
        }
        if symlink_blocked {
            continue;
        }
        let out_path = rc_vfs::normalize_long_path(&dst_dir.join(&rel_path));
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            let cur_name = out_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let remaining_budget = MAX_ZIP_TOTAL_BYTES.saturating_sub(bytes_done);
            let max_entry = remaining_budget.min(MAX_ZIP_FILE_BYTES);
            let start_bytes = bytes_done;
            let mut out_file = File::create(&out_path)?;
            let mut limited = entry.by_ref().take(max_entry.saturating_add(1));
            copy_stream_with_progress(
                &mut limited,
                &mut out_file,
                cancel,
                &mut bytes_done,
                &mut last_emit,
                |bd| {
                    on_progress(ArchiveProgress {
                        is_compress: false,
                        archive_name: archive_name.to_string(),
                        current_file: cur_name.clone(),
                        bytes_done: bd,
                        bytes_total,
                        files_done,
                        files_total,
                        indeterminate: false,
                    });
                },
            )?;
            if bytes_done.saturating_sub(start_bytes) > max_entry {
                drop(out_file);
                let _ = fs::remove_file(&out_path);
                return Err(ArchiveError::CommandFailed(
                    "Archive exceeds safe extraction size limit".into(),
                ));
            }
            drop(out_file);
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                use std::os::unix::fs::PermissionsExt;
                // Strip setuid/setgid/sticky bits for safety while preserving executable/read/write bits.
                let safe_mode = mode & 0o0777;
                if safe_mode != 0 {
                    let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(safe_mode));
                }
            }
            files_done += 1;
            on_progress(ArchiveProgress {
                is_compress: false,
                archive_name: archive_name.to_string(),
                current_file: cur_name,
                bytes_done,
                bytes_total,
                files_done,
                files_total,
                indeterminate: false,
            });
        }
    }
    on_progress(ArchiveProgress {
        is_compress: false,
        archive_name: archive_name.to_string(),
        current_file: String::new(),
        bytes_done: bytes_total.max(bytes_done),
        bytes_total: bytes_total.max(bytes_done),
        files_done: files_total,
        files_total,
        indeterminate: false,
    });
    Ok(())
}

fn wait_child_cancellable(
    child: std::process::Child,
    cancel: &AtomicBool,
    label: &str,
) -> Result<(), ArchiveError> {
    struct ChildGuard(Option<std::process::Child>);
    impl Drop for ChildGuard {
        fn drop(&mut self) {
            if let Some(mut c) = self.0.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
    let mut guard = ChildGuard(Some(child));
    let stderr_handle = guard.0.as_mut().and_then(|c| c.stderr.take());
    let stderr_reader = stderr_handle.map(|mut err| {
        thread::spawn(move || {
            let mut buf = Vec::new();
            let _ = err.by_ref().take(2048).read_to_end(&mut buf);
            String::from_utf8_lossy(&buf).trim().to_string()
        })
    });
    loop {
        if cancel.load(Ordering::Relaxed) {
            if let Some(mut c) = guard.0.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            return Err(ArchiveError::Cancelled);
        }
        let status_opt = match guard.0.as_mut() {
            Some(c) => c.try_wait()?,
            None => return Err(ArchiveError::Cancelled),
        };
        match status_opt {
            Some(status) if status.success() => {
                let _ = guard.0.take();
                return Ok(());
            }
            Some(status) => {
                let _ = guard.0.take();
                let detail = stderr_reader
                    .and_then(|h| h.join().ok())
                    .filter(|s| !s.is_empty());
                let msg = match detail {
                    Some(d) => format!("{label} exited with {status}: {d}"),
                    None => format!("{label} exited with {status}"),
                };
                return Err(ArchiveError::CommandFailed(msg));
            }
            None => thread::sleep(Duration::from_millis(80)),
        }
    }
}

fn extract_with_tar(
    archive_path: &Path,
    dst_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(), ArchiveError> {
    let mut cmd = Command::new("tar");
    cmd.arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(dst_dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn().map_err(|_| ArchiveError::ToolNotFound)?;
    wait_child_cancellable(child, cancel, "tar")
}

fn extract_with_7z(
    archive_path: &Path,
    dst_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(), ArchiveError> {
    let candidates: &[&str] = if cfg!(windows) {
        &[
            "7z",
            r"C:\Program Files\7-Zip\7z.exe",
            r"C:\Program Files (x86)\7-Zip\7z.exe",
            "7za",
        ]
    } else {
        &["7z", "7zz", "7za"]
    };
    for bin in candidates {
        let out_arg = format!("-o{}", dst_dir.to_string_lossy());
        let mut cmd = Command::new(bin);
        cmd.arg("x")
            .arg(&out_arg)
            .arg("-y")
            .arg("--")
            .arg(archive_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            cmd.creation_flags(CREATE_NO_WINDOW);
        }
        match cmd.spawn() {
            Ok(child) => return wait_child_cancellable(child, cancel, bin),
            Err(_) => continue,
        }
    }
    Err(ArchiveError::ToolNotFound)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_and_stem_archive_formats() {
        assert_eq!(
            detect_archive_format(Path::new("/tmp/a.ZIP")),
            Some(ArchiveFormat::Zip)
        );
        assert_eq!(
            detect_archive_format(Path::new("/tmp/a.tar.gz")),
            Some(ArchiveFormat::Tar)
        );
        assert_eq!(
            detect_archive_format(Path::new("/tmp/a.7z")),
            Some(ArchiveFormat::SevenZipOrRar)
        );
        assert_eq!(detect_archive_format(Path::new("/tmp/a.txt")), None);
        assert_eq!(archive_stem(Path::new("/tmp/pkg.tar.gz")), "pkg");
        assert_eq!(archive_stem(Path::new("/tmp/report.zip")), "report");
    }

    #[test]
    fn compress_and_extract_zip_roundtrip_with_progress() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("demo");
        let nested = src_dir.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(src_dir.join("hello.txt"), b"hello zip").unwrap();
        fs::write(nested.join("nested.bin"), b"12345").unwrap();
        let standalone = tmp.path().join("solo.txt");
        fs::write(&standalone, b"solo").unwrap();

        let out_zip = default_zip_output_path(&[src_dir.clone(), standalone.clone()], tmp.path());
        let mut comp_events = Vec::new();
        compress_to_zip_with_progress(
            &[src_dir, standalone],
            &out_zip,
            &Arc::new(AtomicBool::new(false)),
            |p| comp_events.push(p),
        )
        .unwrap();
        assert!(out_zip.exists());
        assert!(comp_events.len() >= 2);
        assert_eq!(comp_events.last().unwrap().files_done, 3);

        let extract_dir = tmp.path().join("out");
        let mut ext_events = Vec::new();
        extract_archive_with_progress(
            &out_zip,
            &extract_dir,
            &Arc::new(AtomicBool::new(false)),
            |p| ext_events.push(p),
        )
        .unwrap();
        assert!(ext_events.len() >= 2);
        assert_eq!(
            fs::read(extract_dir.join("demo/hello.txt")).unwrap(),
            b"hello zip"
        );
        assert_eq!(
            fs::read(extract_dir.join("demo/sub/nested.bin")).unwrap(),
            b"12345"
        );
        assert_eq!(fs::read(extract_dir.join("solo.txt")).unwrap(), b"solo");
    }

    #[test]
    fn compress_cancel_cleans_up_partial_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("big.bin");
        fs::write(&f, vec![7u8; 64]).unwrap();
        let out_zip = tmp.path().join("cancelled.zip");
        let cancel = Arc::new(AtomicBool::new(true));
        let res = compress_to_zip_with_progress(&[f], &out_zip, &cancel, |_| {});
        assert!(matches!(res, Err(ArchiveError::Cancelled)));
        assert!(!out_zip.exists());
    }

    #[test]
    fn compress_cancel_preserves_existing_zip_and_skips_self_inclusion() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("dir");
        fs::create_dir_all(&src_dir).unwrap();
        fs::write(src_dir.join("note.txt"), b"hello").unwrap();
        let out_zip = src_dir.join("existing.zip");
        let sentinel = b"PREVIOUS_ARCHIVE_DATA";
        fs::write(&out_zip, sentinel).unwrap();

        // Cancelled compress must never clobber the existing archive.
        let cancel = Arc::new(AtomicBool::new(true));
        let res = compress_to_zip_with_progress(
            std::slice::from_ref(&src_dir),
            &out_zip,
            &cancel,
            |_| {},
        );
        assert!(matches!(res, Err(ArchiveError::Cancelled)));
        assert_eq!(fs::read(&out_zip).unwrap(), sentinel);

        // Successful compress whose output sits inside the source dir must not include itself.
        let res_ok = compress_to_zip_with_progress(
            &[src_dir],
            &out_zip,
            &Arc::new(AtomicBool::new(false)),
            |_| {},
        );
        assert!(res_ok.is_ok());
        let file = File::open(&out_zip).unwrap();
        let mut archive = ZipArchive::new(file).unwrap();
        let names: Vec<String> = (0..archive.len())
            .filter_map(|i| archive.by_index_raw(i).ok().map(|e| e.name().to_string()))
            .collect();
        assert!(names.iter().any(|n| n.ends_with("note.txt")));
        assert!(!names.iter().any(|n| n.ends_with("existing.zip")));
    }

    #[test]
    fn extract_zip_blocks_path_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("evil.zip");
        {
            let f = File::create(&zip_path).unwrap();
            let mut w = ZipWriter::new(f);
            let opts = SimpleFileOptions::default();
            w.start_file("../escape.txt", opts).unwrap();
            io::Write::write_all(&mut w, b"bad").unwrap();
            w.start_file("safe.txt", opts).unwrap();
            io::Write::write_all(&mut w, b"good").unwrap();
            w.finish().unwrap();
        }
        let dst = tmp.path().join("dst");
        extract_archive(&zip_path, &dst).unwrap();
        assert!(!tmp.path().join("escape.txt").exists());
        assert_eq!(fs::read(dst.join("safe.txt")).unwrap(), b"good");
    }
}
