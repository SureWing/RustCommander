use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};

use crate::{
    split_name_ext, EntryKind, FileEntry, FileFlags, FileSystem, ReadDirOptions, VfsError, VfsPath,
};

const LONG_PATH_THRESHOLD: usize = 240;

/// Normalize a Windows-style path to extended-length (`\\?\` or `\\?\UNC\`) form
/// when it approaches MAX_PATH. Non-Windows paths are returned unchanged.
pub fn normalize_long_path(path: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        normalize_windows_path_str(&path.to_string_lossy())
            .map(PathBuf::from)
            .unwrap_or_else(|| path.to_path_buf())
    }
    #[cfg(not(windows))]
    {
        path.to_path_buf()
    }
}

/// Pure helper so Windows long-path normalization can be unit-tested on any OS.
pub fn normalize_windows_path_str(raw: &str) -> Option<String> {
    if raw.starts_with(r"\\?\") || raw.starts_with(r"\\.\") {
        return None;
    }
    if raw.len() < LONG_PATH_THRESHOLD {
        return None;
    }
    if let Some(rest) = raw.strip_prefix(r"\\") {
        Some(format!(r"\\?\UNC\{rest}"))
    } else if raw.len() >= 3 && raw.as_bytes()[1] == b':' && raw.as_bytes()[2] == b'\\' {
        Some(format!(r"\\?\{raw}"))
    } else {
        None
    }
}

pub fn entry_from_metadata(path: PathBuf, name: String, meta: &Metadata) -> FileEntry {
    let ft = meta.file_type();
    let kind = if ft.is_symlink() {
        // Never follow symlinks to classify them on read_dir; check target type safely on local FS only if needed.
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
            if (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                EntryKind::SymlinkDir
            } else {
                EntryKind::SymlinkFile
            }
        }
        #[cfg(not(windows))]
        {
            if fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false) {
                EntryKind::SymlinkDir
            } else {
                EntryKind::SymlinkFile
            }
        }
    } else if ft.is_dir() {
        EntryKind::Dir
    } else if ft.is_file() {
        EntryKind::File
    } else {
        EntryKind::Other
    };

    let mut flags = FileFlags::empty();
    if kind.is_symlink() {
        flags |= FileFlags::SYMLINK;
    }
    if meta.permissions().readonly() {
        flags |= FileFlags::READONLY;
    }

    #[cfg(unix)]
    {
        if name.starts_with('.') {
            flags |= FileFlags::HIDDEN;
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_HIDDEN: u32 = 0x2;
        const FILE_ATTRIBUTE_SYSTEM: u32 = 0x4;
        const FILE_ATTRIBUTE_ARCHIVE: u32 = 0x20;
        const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
        const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
        const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;

        let attrs = meta.file_attributes();
        if (attrs & FILE_ATTRIBUTE_HIDDEN) != 0 {
            flags |= FileFlags::HIDDEN;
        }
        if (attrs & FILE_ATTRIBUTE_SYSTEM) != 0 {
            flags |= FileFlags::SYSTEM;
        }
        if (attrs & FILE_ATTRIBUTE_ARCHIVE) != 0 {
            flags |= FileFlags::ARCHIVE;
        }
        if (attrs
            & (FILE_ATTRIBUTE_OFFLINE
                | FILE_ATTRIBUTE_RECALL_ON_OPEN
                | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS))
            != 0
        {
            flags |= FileFlags::CLOUD_PLACEHOLDER;
        }
    }

    let (stem, extension) = split_name_ext(&name, kind.is_dir());
    let size = if kind.is_dir() { 0 } else { meta.len() };
    let modified = meta.modified().ok();
    let created = meta.created().ok();
    let accessed = meta.accessed().ok();
    #[cfg(unix)]
    let unix_mode = {
        use std::os::unix::fs::PermissionsExt;
        Some(meta.permissions().mode())
    };
    #[cfg(not(unix))]
    let unix_mode = None;

    FileEntry {
        name,
        stem,
        extension,
        path,
        kind,
        size,
        modified,
        created,
        accessed,
        unix_mode,
        flags,
    }
}

#[derive(Debug, Default, Clone)]
pub struct LocalFs;

impl LocalFs {
    pub fn new() -> Self {
        Self
    }

    pub fn read_dir_sync(path: &Path, opts: ReadDirOptions) -> Result<Vec<FileEntry>, VfsError> {
        let target = normalize_long_path(path);
        let iter = fs::read_dir(&target).map_err(|e| VfsError::io(path, e))?;
        let mut entries = Vec::new();
        for item in iter {
            let dir_entry = match item {
                Ok(d) => d,
                Err(_) => continue,
            };
            let entry_path = dir_entry.path();
            let name = dir_entry.file_name().to_string_lossy().into_owned();
            // Always use symlink_metadata so we never follow links or trigger cloud recall.
            let meta = match fs::symlink_metadata(&entry_path) {
                Ok(m) => m,
                Err(_) => continue,
            };
            let entry = entry_from_metadata(entry_path, name, &meta);
            if !opts.include_hidden && entry.is_hidden() {
                continue;
            }
            entries.push(entry);
        }
        Ok(entries)
    }

    pub fn stat_sync(path: &Path) -> Result<FileEntry, VfsError> {
        let target = normalize_long_path(path);
        let meta = fs::symlink_metadata(&target).map_err(|e| VfsError::io(path, e))?;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        Ok(entry_from_metadata(path.to_path_buf(), name, &meta))
    }
}

impl FileSystem for LocalFs {
    async fn read_dir(
        &self,
        path: &VfsPath,
        opts: ReadDirOptions,
    ) -> Result<Vec<FileEntry>, VfsError> {
        let local = path
            .as_local()
            .ok_or_else(|| VfsError::Unsupported(path.display_path()))?
            .to_path_buf();
        tokio::task::spawn_blocking(move || Self::read_dir_sync(&local, opts))
            .await
            .map_err(|e| VfsError::Join(e.to_string()))?
    }

    async fn stat(&self, path: &Path) -> Result<FileEntry, VfsError> {
        let owned = path.to_path_buf();
        tokio::task::spawn_blocking(move || Self::stat_sync(&owned))
            .await
            .map_err(|e| VfsError::Join(e.to_string()))?
    }

    async fn create_dir(&self, path: &Path) -> Result<(), VfsError> {
        let owned = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let target = normalize_long_path(&owned);
            fs::create_dir(&target).map_err(|e| VfsError::io(&owned, e))
        })
        .await
        .map_err(|e| VfsError::Join(e.to_string()))?
    }

    async fn create_file(&self, path: &Path) -> Result<(), VfsError> {
        let owned = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let target = normalize_long_path(&owned);
            fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&target)
                .map(|_| ())
                .map_err(|e| VfsError::io(&owned, e))
        })
        .await
        .map_err(|e| VfsError::Join(e.to_string()))?
    }

    async fn rename(&self, from: &Path, to: &Path) -> Result<(), VfsError> {
        let from_buf = from.to_path_buf();
        let to_buf = to.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let src = normalize_long_path(&from_buf);
            let dst = normalize_long_path(&to_buf);
            fs::rename(&src, &dst).map_err(|e| VfsError::io(&from_buf, e))
        })
        .await
        .map_err(|e| VfsError::Join(e.to_string()))?
    }

    async fn remove_file(&self, path: &Path) -> Result<(), VfsError> {
        let owned = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let target = normalize_long_path(&owned);
            fs::remove_file(&target).map_err(|e| VfsError::io(&owned, e))
        })
        .await
        .map_err(|e| VfsError::Join(e.to_string()))?
    }

    async fn remove_dir_all(&self, path: &Path) -> Result<(), VfsError> {
        let owned = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let target = normalize_long_path(&owned);
            fs::remove_dir_all(&target).map_err(|e| VfsError::io(&owned, e))
        })
        .await
        .map_err(|e| VfsError::Join(e.to_string()))?
    }
}
