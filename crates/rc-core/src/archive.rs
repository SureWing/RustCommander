use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use thiserror::Error;
use walkdir::WalkDir;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveFormat {
    Zip,
    Tar,
    SevenZipOrRar,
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
    parent.join(format!("{base_stem}.zip"))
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

/// Compress `sources` (files and/or directories) into a single UTF-8 `.zip` archive.
pub fn compress_to_zip(sources: &[PathBuf], out_zip: &Path) -> Result<PathBuf, ArchiveError> {
    if sources.is_empty() {
        return Err(ArchiveError::EmptySelection);
    }
    let file = File::create(out_zip)?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);

    for src in sources {
        if src.is_dir() {
            let root_parent = src.parent().unwrap_or(src);
            for entry in WalkDir::new(src).follow_links(false) {
                let entry = match entry {
                    Ok(e) => e,
                    Err(_) => continue,
                };
                let path = entry.path();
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
                if entry.file_type().is_symlink() {
                    continue;
                }
                if entry.file_type().is_dir() {
                    let dir_name = if rel_str.ends_with('/') {
                        rel_str
                    } else {
                        format!("{rel_str}/")
                    };
                    writer.add_directory(dir_name, options)?;
                } else if entry.file_type().is_file() {
                    writer.start_file(rel_str, options)?;
                    let mut src_file = File::open(path)?;
                    io::copy(&mut src_file, &mut writer)?;
                }
            }
        } else if src.is_file() {
            let name = src
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "file".to_string());
            writer.start_file(name, options)?;
            let mut src_file = File::open(src)?;
            io::copy(&mut src_file, &mut writer)?;
        }
    }

    writer.finish()?;
    Ok(out_zip.to_path_buf())
}

/// Extract an archive into `dst_dir` (pure Rust for `.zip` with Zip-Slip protection;
/// system `tar` / `7z` for other archive formats).
pub fn extract_archive(archive_path: &Path, dst_dir: &Path) -> Result<PathBuf, ArchiveError> {
    let format = detect_archive_format(archive_path)
        .ok_or_else(|| ArchiveError::UnsupportedFormat(archive_path.display().to_string()))?;
    fs::create_dir_all(dst_dir)?;

    match format {
        ArchiveFormat::Zip => extract_zip(archive_path, dst_dir)?,
        ArchiveFormat::Tar => extract_with_tar(archive_path, dst_dir)?,
        ArchiveFormat::SevenZipOrRar => extract_with_7z(archive_path, dst_dir)?,
    }
    Ok(dst_dir.to_path_buf())
}

fn extract_zip(archive_path: &Path, dst_dir: &Path) -> Result<(), ArchiveError> {
    let file = File::open(archive_path)?;
    let mut archive = ZipArchive::new(file)?;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        // `enclosed_name` guards against Zip-Slip path traversal (`..` / absolute paths).
        let Some(rel_path) = entry.enclosed_name() else {
            continue;
        };
        let out_path = dst_dir.join(rel_path);
        if entry.is_dir() {
            fs::create_dir_all(&out_path)?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut out_file = File::create(&out_path)?;
            io::copy(&mut entry, &mut out_file)?;
        }
    }
    Ok(())
}

fn extract_with_tar(archive_path: &Path, dst_dir: &Path) -> Result<(), ArchiveError> {
    let status = Command::new("tar")
        .arg("-xf")
        .arg(archive_path)
        .arg("-C")
        .arg(dst_dir)
        .status()
        .map_err(|_| ArchiveError::ToolNotFound)?;
    if !status.success() {
        return Err(ArchiveError::CommandFailed(format!(
            "tar exited with {status}"
        )));
    }
    Ok(())
}

fn extract_with_7z(archive_path: &Path, dst_dir: &Path) -> Result<(), ArchiveError> {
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
        match Command::new(bin)
            .arg("x")
            .arg(archive_path)
            .arg(&out_arg)
            .arg("-y")
            .status()
        {
            Ok(st) if st.success() => return Ok(()),
            Ok(st) => {
                return Err(ArchiveError::CommandFailed(format!(
                    "{bin} exited with {st}"
                )));
            }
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
    fn compress_and_extract_zip_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        let src_dir = tmp.path().join("demo");
        let nested = src_dir.join("sub");
        fs::create_dir_all(&nested).unwrap();
        fs::write(src_dir.join("hello.txt"), b"hello zip").unwrap();
        fs::write(nested.join("nested.bin"), b"12345").unwrap();
        let standalone = tmp.path().join("solo.txt");
        fs::write(&standalone, b"solo").unwrap();

        let out_zip = default_zip_output_path(&[src_dir.clone(), standalone.clone()], tmp.path());
        compress_to_zip(&[src_dir, standalone], &out_zip).unwrap();
        assert!(out_zip.exists());

        let extract_dir = tmp.path().join("out");
        extract_archive(&out_zip, &extract_dir).unwrap();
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
