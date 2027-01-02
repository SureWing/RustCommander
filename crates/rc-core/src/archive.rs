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
    if fs::symlink_metadata(rc_vfs::normalize_long_path(&candidate)).is_err() {
        return candidate;
    }
    for n in 1..=9999 {
        let alt = parent.join(format!("{base_stem} ({n}).zip"));
        if fs::symlink_metadata(rc_vfs::normalize_long_path(&alt)).is_err() {
            return alt;
        }
    }
    parent.join(format!("{base_stem}_{}.zip", uuid::Uuid::new_v4().simple()))
}

/// Determine the output `.zip` path for compressing `sources` inside `dst_dir`.
pub fn default_zip_output_path(sources: &[PathBuf], dst_dir: &Path) -> PathBuf {
    let base_stem = if sources.len() == 1 {
        let item = &sources[0];
        let is_dir = fs::symlink_metadata(rc_vfs::normalize_long_path(item))
            .is_ok_and(|m| m.file_type().is_dir());
        if is_dir {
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

fn path_might_contain(parent_canon: Option<&Path>, src_canon: Option<&Path>) -> bool {
    match (parent_canon, src_canon) {
        (Some(p), Some(s)) => p == s || p.starts_with(s),
        _ => true,
    }
}

fn is_excluded_path(
    path: &Path,
    need_check: bool,
    out_canon: Option<&Path>,
    tmp_canon: Option<&Path>,
    out_name: Option<&std::ffi::OsStr>,
    tmp_name: Option<&std::ffi::OsStr>,
) -> bool {
    if !need_check {
        return false;
    }
    let fname = path.file_name();
    if fname != out_name && fname != tmp_name {
        return false;
    }
    if let Ok(p_canon) = fs::canonicalize(rc_vfs::normalize_long_path(path)) {
        return out_canon == Some(p_canon.as_path()) || tmp_canon == Some(p_canon.as_path());
    }
    false
}

fn scan_sources(
    sources: &[PathBuf],
    out_parent_canon: Option<&Path>,
    out_canon: Option<&Path>,
    out_name: Option<&std::ffi::OsStr>,
) -> (usize, u64) {
    let mut files = 0usize;
    let mut bytes = 0u64;
    for src in sources {
        let src_norm = rc_vfs::normalize_long_path(src);
        let Ok(meta) = fs::symlink_metadata(&src_norm) else {
            continue;
        };
        if rc_vfs::is_symlink_or_junction_at(&src_norm, &meta) {
            continue;
        }
        let src_canon = out_parent_canon.and_then(|_| fs::canonicalize(&src_norm).ok());
        let check_out = path_might_contain(out_parent_canon, src_canon.as_deref());
        if meta.file_type().is_dir() {
            let mut it = WalkDir::new(&src_norm).follow_links(false).into_iter();
            while let Some(Ok(entry)) = it.next() {
                let p = entry.path();
                let Ok(m) = entry.metadata() else {
                    continue;
                };
                if entry.depth() > 0 && rc_vfs::is_symlink_or_junction_at(p, &m) {
                    if m.file_type().is_dir() {
                        it.skip_current_dir();
                    }
                    continue;
                }
                if m.file_type().is_file()
                    && !is_excluded_path(p, check_out, out_canon, None, out_name, None)
                {
                    files += 1;
                    bytes = bytes.saturating_add(m.len());
                }
            }
        } else if meta.file_type().is_file()
            && !is_excluded_path(&src_norm, check_out, out_canon, None, out_name, None)
        {
            files += 1;
            bytes = bytes.saturating_add(meta.len());
        }
    }
    (files, bytes)
}

const MAX_ZIP_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;
const MAX_ZIP_TOTAL_BYTES: u64 = 16 * 1024 * 1024 * 1024;

fn disambiguate_zip_entry(name: &str, used: &mut std::collections::HashSet<String>) -> String {
    let key = name.trim_end_matches('/');
    if used.insert(key.to_string()) {
        return key.to_string();
    }
    let (dir_prefix, base_name) = match key.rfind('/') {
        Some(idx) => (&key[..=idx], &key[idx + 1..]),
        None => ("", key),
    };
    let (stem, ext) = rc_vfs::split_name_ext(base_name, false);
    for i in 1..=10_000 {
        let candidate = if ext.is_empty() {
            format!("{dir_prefix}{stem} ({i})")
        } else {
            format!("{dir_prefix}{stem} ({i}).{ext}")
        };
        if used.insert(candidate.clone()) {
            return candidate;
        }
    }
    let fallback = format!("{key}_{}", uuid::Uuid::new_v4().simple());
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
    let out_norm = rc_vfs::normalize_long_path(out_zip);
    let parent_dir = out_norm
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent_dir)?;

    let archive_name = out_zip
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let out_canon = fs::canonicalize(&out_norm).ok();
    let out_parent_canon = fs::canonicalize(parent_dir).ok();
    let out_name = out_norm.file_name();
    let (files_total, bytes_total) = scan_sources(
        sources,
        out_parent_canon.as_deref(),
        out_canon.as_deref(),
        out_name,
    );
    let mut files_done = 0usize;
    let mut dirs_added = 0usize;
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

    let tmp_zip = rc_vfs::normalize_long_path(
        &parent_dir.join(format!(".rc_zip_{}.tmp", uuid::Uuid::new_v4().simple())),
    );
    let tmp_name = tmp_zip.file_name();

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
            let src_norm = rc_vfs::normalize_long_path(src);
            let src_meta = fs::symlink_metadata(&src_norm)?;
            // Never follow top-level symlinks or Windows junctions into unrelated trees.
            if rc_vfs::is_symlink_or_junction_at(&src_norm, &src_meta) {
                continue;
            }
            let src_canon = out_parent_canon
                .as_ref()
                .and_then(|_| fs::canonicalize(&src_norm).ok());
            let check_out = path_might_contain(out_parent_canon.as_deref(), src_canon.as_deref());
            if src_meta.file_type().is_dir() {
                let root_parent = src_norm.parent().unwrap_or(src_norm.as_path());
                let mut it = WalkDir::new(&src_norm).follow_links(false).into_iter();
                while let Some(entry_res) = it.next() {
                    if cancel.load(Ordering::Relaxed) {
                        return Err(ArchiveError::Cancelled);
                    }
                    let entry = match entry_res {
                        Ok(e) => e,
                        Err(_) => continue,
                    };
                    let path = entry.path();
                    // Guard against self-inclusion when `out_zip` lives inside a source folder.
                    if is_excluded_path(
                        path,
                        check_out,
                        out_canon.as_deref(),
                        tmp_canon.as_deref(),
                        out_name,
                        tmp_name,
                    ) {
                        continue;
                    }
                    let Ok(entry_meta) = entry.metadata() else {
                        continue;
                    };
                    if rc_vfs::is_symlink_or_junction_at(path, &entry_meta) {
                        if entry_meta.file_type().is_dir() {
                            it.skip_current_dir();
                        }
                        continue;
                    }
                    let Ok(rel) = path.strip_prefix(root_parent) else {
                        continue;
                    };
                    let rel_str = rel
                        .components()
                        .map(|c| c.as_os_str().to_string_lossy())
                        .collect::<Vec<_>>()
                        .join("/");
                    if rel_str.is_empty() {
                        continue;
                    }
                    if entry_meta.file_type().is_dir() {
                        let base_name = disambiguate_zip_entry(&rel_str, &mut used_names);
                        writer.add_directory(format!("{base_name}/"), options)?;
                        dirs_added += 1;
                    } else if entry_meta.file_type().is_file() {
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
                if is_excluded_path(
                    &src_norm,
                    check_out,
                    out_canon.as_deref(),
                    tmp_canon.as_deref(),
                    out_name,
                    tmp_name,
                ) {
                    continue;
                }
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "file".to_string());
                let entry_name = disambiguate_zip_entry(&name, &mut used_names);
                writer.start_file(entry_name, options)?;
                let mut src_file = File::open(&src_norm)?;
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
        if files_done == 0 && dirs_added == 0 {
            return Err(ArchiveError::EmptySelection);
        }
        writer.finish()?;
        Ok(())
    })();

    if let Err(err) = res {
        let _ = fs::remove_file(&tmp_zip);
        return Err(err);
    }

    // Atomically move finished archive into place without ever wiping an existing archive on failure.
    if let Err(first_err) = fs::rename(&tmp_zip, &out_norm) {
        if let Ok(ometa) = fs::symlink_metadata(&out_norm) {
            if ometa.file_type().is_dir() && !rc_vfs::is_symlink_or_junction_at(&out_norm, &ometa) {
                let _ = fs::remove_file(&tmp_zip);
                return Err(ArchiveError::Io(first_err));
            }
            let bak = rc_vfs::normalize_long_path(
                &parent_dir.join(format!(".rc_zip_bak_{}", uuid::Uuid::new_v4().simple())),
            );
            if fs::rename(&out_norm, &bak).is_err() {
                let _ = fs::remove_file(&tmp_zip);
                return Err(ArchiveError::Io(first_err));
            }
            if let Err(err) = fs::rename(&tmp_zip, &out_norm) {
                let _ = fs::rename(&bak, &out_norm);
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
    let archive_norm = rc_vfs::normalize_long_path(archive_path);
    let dst_norm = rc_vfs::normalize_long_path(dst_dir);
    fs::create_dir_all(&dst_norm)?;

    let archive_name = archive_path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();

    match format {
        ArchiveFormat::Zip => extract_zip_with_progress(
            &archive_norm,
            &dst_norm,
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
            extract_with_tar(&archive_norm, &dst_norm, cancel)?;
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
            extract_with_7z(&archive_norm, &dst_norm, cancel)?;
        }
    }
    Ok(dst_dir.to_path_buf())
}

fn replace_file_atomically(tmp_path: &Path, out_path: &Path) -> Result<(), ArchiveError> {
    if let Ok(ometa) = fs::symlink_metadata(out_path) {
        if ometa.file_type().is_dir() && !rc_vfs::is_symlink_or_junction_at(out_path, &ometa) {
            return Err(ArchiveError::Io(io::Error::new(
                io::ErrorKind::IsADirectory,
                format!(
                    "cannot overwrite directory with file: {}",
                    out_path.display()
                ),
            )));
        }
    }
    if let Err(first_err) = fs::rename(tmp_path, out_path) {
        if fs::symlink_metadata(out_path).is_ok() {
            let parent = out_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            let bak = parent.join(format!(".rc_ext_bak_{}", uuid::Uuid::new_v4().simple()));
            if fs::rename(out_path, &bak).is_err() {
                return Err(ArchiveError::Io(first_err));
            }
            if let Err(err) = fs::rename(tmp_path, out_path) {
                let _ = fs::rename(&bak, out_path);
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
            let _ = remove_symlink_or_file(&bak);
        } else {
            return Err(ArchiveError::Io(first_err));
        }
    }
    Ok(())
}

fn remove_symlink_or_file(path: &Path) -> io::Result<()> {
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
    let file = File::open(rc_vfs::normalize_long_path(archive_path))?;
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
    #[cfg(unix)]
    let mut deferred_modes: Vec<(PathBuf, u32)> = Vec::new();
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
        // Reject paths traversing pre-existing symlinks or NTFS junctions inside `dst_dir`.
        let mut check_path = dst_dir.to_path_buf();
        let mut symlink_blocked = false;
        for comp in rel_path.components() {
            check_path.push(comp);
            let check_norm = rc_vfs::normalize_long_path(&check_path);
            if let Ok(m) = fs::symlink_metadata(&check_norm) {
                if rc_vfs::is_symlink_or_junction_at(&check_norm, &m) {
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
            if let Ok(m) = fs::symlink_metadata(&out_path) {
                if !m.file_type().is_dir() {
                    return Err(ArchiveError::Io(io::Error::new(
                        io::ErrorKind::AlreadyExists,
                        format!(
                            "cannot create directory over existing file: {}",
                            out_path.display()
                        ),
                    )));
                }
            }
            fs::create_dir_all(&out_path)?;
        } else {
            let cur_name = out_path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let parent = out_path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(dst_dir);
            fs::create_dir_all(parent)?;
            if let Ok(m) = fs::symlink_metadata(&out_path) {
                if m.file_type().is_dir() && !rc_vfs::is_symlink_or_junction_at(&out_path, &m) {
                    return Err(ArchiveError::Io(io::Error::new(
                        io::ErrorKind::IsADirectory,
                        format!(
                            "cannot overwrite directory with file: {}",
                            out_path.display()
                        ),
                    )));
                }
            }
            let remaining_budget = MAX_ZIP_TOTAL_BYTES.saturating_sub(bytes_done);
            let max_entry = remaining_budget.min(MAX_ZIP_FILE_BYTES);
            let start_bytes = bytes_done;
            let tmp_path = rc_vfs::normalize_long_path(
                &parent.join(format!(".rc_ext_{}", uuid::Uuid::new_v4().simple())),
            );
            let write_res = (|| -> Result<(), ArchiveError> {
                let mut out_file = File::create(&tmp_path)?;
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
                    return Err(ArchiveError::CommandFailed(
                        "Archive exceeds safe extraction size limit".into(),
                    ));
                }
                out_file.flush()?;
                drop(out_file);
                replace_file_atomically(&tmp_path, &out_path)
            })();
            if let Err(err) = write_res {
                let _ = fs::remove_file(&tmp_path);
                return Err(err);
            }
            #[cfg(unix)]
            if let Some(mode) = entry.unix_mode() {
                // Strip setuid/setgid/sticky bits and defer applying permissions until after
                // extraction completes so duplicate entries overwrite cleanly without PermissionDenied.
                let safe_mode = mode & 0o0777;
                if safe_mode != 0 {
                    deferred_modes.push((out_path, safe_mode));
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
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for (path, safe_mode) in deferred_modes {
            let _ = fs::set_permissions(&path, fs::Permissions::from_mode(safe_mode));
        }
    }
    on_progress(ArchiveProgress {
        is_compress: false,
        archive_name: archive_name.to_string(),
        current_file: String::new(),
        bytes_done: bytes_total.max(bytes_done),
        bytes_total: bytes_total.max(bytes_done),
        files_done,
        files_total,
        indeterminate: false,
    });
    Ok(())
}

fn spawn_stderr_drainer(
    stderr: Option<std::process::ChildStderr>,
) -> Option<thread::JoinHandle<String>> {
    stderr.map(|mut err| {
        thread::spawn(move || {
            let mut retained = Vec::new();
            let mut scratch = [0u8; 4096];
            loop {
                match err.read(&mut scratch) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        if retained.len() < 2048 {
                            let take = (2048 - retained.len()).min(n);
                            retained.extend_from_slice(&scratch[..take]);
                        }
                    }
                }
            }
            String::from_utf8_lossy(&retained).trim().to_string()
        })
    })
}

fn wait_child_cancellable(
    child: std::process::Child,
    cancel: &AtomicBool,
    label: &str,
) -> Result<(), ArchiveError> {
    wait_child_with_stdout(child, cancel, label, false).map(|_| ())
}

fn wait_child_with_stdout(
    child: std::process::Child,
    cancel: &AtomicBool,
    label: &str,
    capture_stdout: bool,
) -> Result<String, ArchiveError> {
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
    let stderr_reader = spawn_stderr_drainer(guard.0.as_mut().and_then(|c| c.stderr.take()));
    let stdout_reader = if capture_stdout {
        guard
            .0
            .as_mut()
            .and_then(|c| c.stdout.take())
            .map(|mut out| {
                thread::spawn(move || {
                    let mut buf = Vec::new();
                    let _ = out.by_ref().take(16 * 1024 * 1024).read_to_end(&mut buf);
                    String::from_utf8_lossy(&buf).into_owned()
                })
            })
    } else {
        None
    };

    loop {
        if cancel.load(Ordering::Relaxed) {
            if let Some(mut c) = guard.0.take() {
                let _ = c.kill();
                let _ = c.wait();
            }
            if let Some(h) = stderr_reader {
                let _ = h.join();
            }
            if let Some(h) = stdout_reader {
                let _ = h.join();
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
                if let Some(h) = stderr_reader {
                    let _ = h.join();
                }
                let stdout = stdout_reader
                    .and_then(|h| h.join().ok())
                    .unwrap_or_default();
                return Ok(stdout);
            }
            Some(status) => {
                let _ = guard.0.take();
                let detail = stderr_reader
                    .and_then(|h| h.join().ok())
                    .filter(|s| !s.is_empty());
                if let Some(h) = stdout_reader {
                    let _ = h.join();
                }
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

fn is_unsafe_tar_path(entry: &str) -> bool {
    let trimmed = entry.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return false;
    }
    if trimmed.starts_with('/') || trimmed.starts_with('\\') {
        return true;
    }
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        return true;
    }
    trimmed.split(['/', '\\']).any(|seg| seg == "..")
}

/// Returns `true` if a symlink/hardlink target must not be extracted.
///
/// Policy: a target that is absolute, drive-qualified, or contains a `..` component is
/// refused, even when it would resolve inside the destination. The check is lexical (it
/// only sees `tar -tv` output), so a per-entry depth check alone would accept a chain
/// such as `a/b -> .` followed by `a/b/link -> ..`, which points outside the
/// destination. Refusing `..` outright keeps every link strictly downward, so no chain
/// of links can climb out. The depth walk below is a second line of defence; it only
/// matters if that rule is ever relaxed.
fn link_target_escapes(entry_name: &str, target: &str) -> bool {
    if is_unsafe_tar_path(target) {
        return true;
    }
    let mut depth: isize = entry_name
        .trim_end_matches('/')
        .split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != ".")
        .count()
        .saturating_sub(1) as isize;
    for seg in target.split(['/', '\\']) {
        match seg {
            "" | "." => {}
            ".." => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            _ => depth += 1,
        }
    }
    false
}

fn validate_tar_archive(archive_path: &Path, cancel: &AtomicBool) -> Result<(), ArchiveError> {
    let mut cmd_names = Command::new("tar");
    cmd_names
        .arg("-t")
        .arg("-f")
        .arg(archive_path)
        .arg("--")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd_names.creation_flags(CREATE_NO_WINDOW);
    }
    let names_child = cmd_names.spawn().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            ArchiveError::ToolNotFound
        } else {
            ArchiveError::Io(e)
        }
    })?;
    let names_out = wait_child_with_stdout(names_child, cancel, "tar", true)?;
    for line in names_out.lines() {
        if is_unsafe_tar_path(line) {
            return Err(ArchiveError::CommandFailed(format!(
                "refusing unsafe archive path: {line}"
            )));
        }
    }

    let mut cmd_verbose = Command::new("tar");
    cmd_verbose
        .arg("-t")
        .arg("-v")
        .arg("-f")
        .arg(archive_path)
        .arg("--")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd_verbose.creation_flags(CREATE_NO_WINDOW);
    }
    let verbose_child = cmd_verbose.spawn().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            ArchiveError::ToolNotFound
        } else {
            ArchiveError::Io(e)
        }
    })?;
    let verbose_out = wait_child_with_stdout(verbose_child, cancel, "tar", true)?;
    for line in verbose_out.lines() {
        let Some(kind) = line.chars().next() else {
            continue;
        };
        match kind {
            'c' | 'b' | 'p' => {
                return Err(ArchiveError::CommandFailed(
                    "refusing special device/FIFO entry in tar archive".into(),
                ));
            }
            'l' => {
                if let Some((left, target)) = line.rsplit_once(" -> ") {
                    if let Some((_, first_target)) = line.split_once(" -> ") {
                        if first_target.trim() != target.trim() {
                            return Err(ArchiveError::CommandFailed(format!(
                                "refusing ambiguous symlink entry in tar archive: {line}"
                            )));
                        }
                    }
                    let name = left.split_whitespace().last().unwrap_or("");
                    if link_target_escapes(name, target.trim()) {
                        return Err(ArchiveError::CommandFailed(format!(
                            "refusing escaping symlink in tar archive: {target}"
                        )));
                    }
                }
            }
            'h' => {
                if let Some((left, target)) = line.rsplit_once(" link to ") {
                    if let Some((_, first_target)) = line.split_once(" link to ") {
                        if first_target.trim() != target.trim() {
                            return Err(ArchiveError::CommandFailed(format!(
                                "refusing ambiguous hardlink entry in tar archive: {line}"
                            )));
                        }
                    }
                    let name = left.split_whitespace().last().unwrap_or("");
                    if link_target_escapes(name, target.trim()) {
                        return Err(ArchiveError::CommandFailed(format!(
                            "refusing escaping hardlink in tar archive: {target}"
                        )));
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

fn extract_with_tar(
    archive_path: &Path,
    dst_dir: &Path,
    cancel: &AtomicBool,
) -> Result<(), ArchiveError> {
    validate_tar_archive(archive_path, cancel)?;
    let mut cmd = Command::new("tar");
    cmd.arg("--no-same-owner")
        .arg("--no-same-permissions")
        .arg("-C")
        .arg(dst_dir)
        .arg("-x")
        .arg("-f")
        .arg(archive_path)
        .arg("--")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let child = cmd.spawn().map_err(|e| {
        if e.kind() == io::ErrorKind::NotFound {
            ArchiveError::ToolNotFound
        } else {
            ArchiveError::Io(e)
        }
    })?;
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
            Err(e) if e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) => return Err(ArchiveError::Io(e)),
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

    #[cfg(unix)]
    #[test]
    fn unique_zip_path_detects_broken_symlink() {
        let tmp = tempfile::tempdir().unwrap();
        let broken = tmp.path().join("demo.zip");
        std::os::unix::fs::symlink(tmp.path().join("missing_target"), &broken).unwrap();
        assert_eq!(
            unique_zip_path(tmp.path(), "demo"),
            tmp.path().join("demo (1).zip")
        );
    }

    #[test]
    fn disambiguate_zip_entry_handles_dotfiles_and_dir_file_collision() {
        let mut used = std::collections::HashSet::new();
        assert_eq!(
            disambiguate_zip_entry("dir/.gitignore", &mut used),
            "dir/.gitignore"
        );
        assert_eq!(
            disambiguate_zip_entry("dir/.gitignore", &mut used),
            "dir/.gitignore (1)"
        );
        assert_eq!(disambiguate_zip_entry("foo/", &mut used), "foo");
        assert_eq!(disambiguate_zip_entry("foo", &mut used), "foo (1)");
    }

    #[test]
    fn tar_path_safety_rejects_traversal_and_escaping_links() {
        assert!(is_unsafe_tar_path("../evil.txt"));
        assert!(is_unsafe_tar_path("/etc/passwd"));
        assert!(is_unsafe_tar_path(r"C:\Windows\system32"));
        assert!(!is_unsafe_tar_path("sub/ok.txt"));
        assert!(link_target_escapes("sub/link", "../../outside"));
        assert!(link_target_escapes("sub/link", "/etc/shadow"));
        // `..` is refused even when the target stays inside the destination: the check
        // is lexical and cannot see link chains. See `link_target_escapes`.
        assert!(link_target_escapes("sub/link", "../other.txt"));
        assert!(!link_target_escapes("sub/link", "other.txt"));
        assert!(!link_target_escapes("sub/link", "./other.txt"));
    }
}
