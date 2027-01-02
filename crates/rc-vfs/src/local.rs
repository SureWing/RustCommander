use std::fs::{self, Metadata};
use std::path::{Path, PathBuf};

use crate::{
    split_name_ext, EntryKind, FileEntry, FileFlags, FileSystem, ReadDirOptions, VfsError, VfsPath,
};

const LONG_PATH_THRESHOLD: usize = 240;

/// Strip Windows extended-length path prefixes (`\\?\UNC\server\share` -> `\\server\share`,
/// `\\?\C:\foo` -> `C:\foo`). Other strings are returned unchanged.
pub fn strip_extended_path_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.to_string()
    }
}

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

/// Normalize a path string for platform-insensitive comparison.
/// On Windows the result is lower-cased, uses `\` as separator and has no
/// extended-length prefix or trailing separator. On other platforms the input
/// is returned unchanged.
#[cfg(any(windows, test))]
pub fn comparison_key(path: &Path) -> String {
    let raw = path.to_string_lossy();
    strip_extended_path_prefix(&raw)
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

/// Compare two paths for equality, ignoring differences that are not
/// significant on the current platform.
///
/// On Windows paths are compared case-insensitively and the `\\?\`
/// extended-length prefix is ignored, so a path reported by the OS (which may
/// be prefixed and may use a different case) still matches the path the user
/// sees. On other platforms this is plain [`Path`] equality.
pub fn paths_equal(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        comparison_key(a) == comparison_key(b)
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

/// Compare the parent directory of `child` with `dir`.
pub fn same_parent(child: &Path, dir: &Path) -> bool {
    child.parent().is_some_and(|p| paths_equal(p, dir))
}

/// Pure helper so Windows long-path normalization can be unit-tested on any OS.
pub fn normalize_windows_path_str(raw: &str) -> Option<String> {
    let normalized = raw.replace('/', r"\");
    if normalized.starts_with(r"\\?\") || normalized.starts_with(r"\\.\") {
        return None;
    }
    if normalized.encode_utf16().count() < LONG_PATH_THRESHOLD {
        return None;
    }
    // Reject relative `.` / `..` segments (including trailing `\.` or `\..`),
    // duplicate internal separators, or trailing dots/spaces that Win32 normally strips.
    let body = normalized.strip_prefix(r"\\").or_else(|| {
        if normalized.len() >= 3
            && normalized.as_bytes()[1] == b':'
            && normalized.as_bytes()[2] == b'\\'
        {
            Some(&normalized[3..])
        } else {
            None
        }
    })?;
    if body.contains(r"\\") {
        return None;
    }
    for seg in body.split('\\') {
        if seg == "." || seg == ".." {
            return None;
        }
        if !seg.is_empty() && (seg.ends_with('.') || seg.ends_with(' ')) {
            return None;
        }
    }
    if let Some(rest) = normalized.strip_prefix(r"\\") {
        Some(format!(r"\\?\UNC\{rest}"))
    } else if normalized.len() >= 3
        && normalized.as_bytes()[1] == b':'
        && normalized.as_bytes()[2] == b'\\'
    {
        Some(format!(r"\\?\{normalized}"))
    } else {
        None
    }
}

/// Returns true if `meta` represents a symlink OR (on Windows) a non-cloud directory reparse point.
/// Prefer [`is_symlink_or_junction_at`] whenever the path is available so NTFS junctions and
/// directory symlinks are distinguished accurately from OneDrive/iCloud/Dropbox folders.
#[cfg(windows)]
pub fn is_symlink_or_junction(meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
    const FILE_ATTRIBUTE_OFFLINE: u32 = 0x1000;
    const FILE_ATTRIBUTE_RECALL_ON_OPEN: u32 = 0x0004_0000;
    const FILE_ATTRIBUTE_PINNED: u32 = 0x0008_0000;
    const FILE_ATTRIBUTE_UNPINNED: u32 = 0x0010_0000;
    const FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS: u32 = 0x0040_0000;
    const CLOUD_ATTRS: u32 = FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_OPEN
        | FILE_ATTRIBUTE_PINNED
        | FILE_ATTRIBUTE_UNPINNED
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS;
    let attrs = meta.file_attributes();
    (attrs & FILE_ATTRIBUTE_REPARSE_POINT) != 0
        && (attrs & FILE_ATTRIBUTE_DIRECTORY) != 0
        && (attrs & CLOUD_ATTRS) == 0
}

#[cfg(not(windows))]
pub fn is_symlink_or_junction(meta: &Metadata) -> bool {
    meta.file_type().is_symlink()
}

/// Returns true if `path` / `meta` represents a symlink OR (on Windows) an NTFS mount point /
/// junction (`IO_REPARSE_TAG_MOUNT_POINT` = `0xA000_0003`) or directory symlink
/// (`IO_REPARSE_TAG_SYMLINK` = `0xA000_000C`), without misclassifying cloud-sync folders
/// (OneDrive, iCloud, Dropbox) as junctions.
#[cfg(windows)]
pub fn is_symlink_or_junction_at(path: &Path, meta: &Metadata) -> bool {
    if meta.file_type().is_symlink() {
        return true;
    }
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{FindClose, FindFirstFileW, WIN32_FIND_DATAW};

    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x0400;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
    const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
    const IO_REPARSE_TAG_SYMLINK: u32 = 0xA000_000C;

    let attrs = meta.file_attributes();
    if (attrs & FILE_ATTRIBUTE_REPARSE_POINT) == 0 || (attrs & FILE_ATTRIBUTE_DIRECTORY) == 0 {
        return false;
    }

    // `FindFirstFileW` fails if a non-root directory path ends with a trailing separator.
    let norm = normalize_long_path(path);
    let raw = norm.to_string_lossy();
    let trimmed = if raw.len() > 3 && !raw.ends_with(r":\") {
        raw.trim_end_matches(['\\', '/'])
    } else {
        raw.as_ref()
    };
    let wide: Vec<u16> = std::ffi::OsStr::new(trimmed)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    unsafe {
        let mut data: WIN32_FIND_DATAW = std::mem::zeroed();
        let handle = FindFirstFileW(wide.as_ptr(), &mut data);
        if handle == INVALID_HANDLE_VALUE {
            return false;
        }
        let tag = data.dwReserved0;
        let _ = FindClose(handle);
        tag == IO_REPARSE_TAG_MOUNT_POINT || tag == IO_REPARSE_TAG_SYMLINK
    }
}

#[cfg(not(windows))]
pub fn is_symlink_or_junction_at(_path: &Path, meta: &Metadata) -> bool {
    meta.file_type().is_symlink()
}

pub fn entry_from_metadata(path: PathBuf, name: String, meta: &Metadata) -> FileEntry {
    entry_from_metadata_inner(path, name, meta, true)
}

fn entry_from_metadata_inner(
    path: PathBuf,
    name: String,
    meta: &Metadata,
    resolve_symlink_kind: bool,
) -> FileEntry {
    let ft = meta.file_type();
    let kind = if ft.is_symlink() {
        #[cfg(windows)]
        {
            let _ = resolve_symlink_kind;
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
            if resolve_symlink_kind && fs::metadata(&path).map(|m| m.is_dir()).unwrap_or(false) {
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
    #[cfg(target_os = "macos")]
    {
        use std::os::macos::fs::MetadataExt;
        const UF_HIDDEN: u32 = 0x8000;
        if (meta.st_flags() & UF_HIDDEN) != 0 {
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
            let raw_entry_path = dir_entry.path();
            let entry_target = normalize_long_path(&raw_entry_path);
            #[cfg(windows)]
            let entry_path = PathBuf::from(strip_extended_path_prefix(
                &raw_entry_path.to_string_lossy(),
            ));
            #[cfg(not(windows))]
            let entry_path = raw_entry_path;
            let name = dir_entry.file_name().to_string_lossy().into_owned();
            // Always use symlink_metadata on normalized long paths so we never follow links or drop >260 char entries.
            let meta = match fs::symlink_metadata(&entry_target) {
                Ok(m) => m,
                Err(_) => continue,
            };
            #[cfg(unix)]
            let resolve_symlink_kind = true;
            #[cfg(not(unix))]
            let resolve_symlink_kind = false;
            let entry = entry_from_metadata_inner(entry_path, name, &meta, resolve_symlink_kind);
            if !opts.include_hidden && entry.is_hidden() {
                continue;
            }
            entries.push(entry);
        }
        Ok(entries)
    }

    pub fn remove_file_sync(path: &Path) -> Result<(), VfsError> {
        let target = normalize_long_path(path);
        let cleared = clear_readonly_if_windows(&target);
        let res = fs::remove_file(&target);
        if res.is_err() && cleared {
            restore_readonly_if_windows(&target);
        }
        res.map_err(|e| VfsError::io(path, e))
    }

    pub fn remove_dir_all_sync(path: &Path) -> Result<(), VfsError> {
        let target = normalize_long_path(path);
        let cleared = clear_readonly_recursive_if_windows(&target);
        let res = fs::remove_dir_all(&target);
        if res.is_err() {
            for p in cleared {
                restore_readonly_if_windows(&p);
            }
        }
        res.map_err(|e| VfsError::io(path, e))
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
        tokio::task::spawn_blocking(move || Self::remove_file_sync(&owned))
            .await
            .map_err(|e| VfsError::Join(e.to_string()))?
    }

    async fn remove_dir_all(&self, path: &Path) -> Result<(), VfsError> {
        let owned = path.to_path_buf();
        tokio::task::spawn_blocking(move || Self::remove_dir_all_sync(&owned))
            .await
            .map_err(|e| VfsError::Join(e.to_string()))?
    }
}

#[cfg(windows)]
fn clear_readonly_if_windows(path: &Path) -> bool {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if is_symlink_or_junction_at(path, &meta) {
            return false;
        }
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            return fs::set_permissions(path, perms).is_ok();
        }
    }
    false
}

#[cfg(not(windows))]
fn clear_readonly_if_windows(_path: &Path) -> bool {
    false
}

#[cfg(windows)]
fn restore_readonly_if_windows(path: &Path) {
    if let Ok(meta) = fs::symlink_metadata(path) {
        if is_symlink_or_junction_at(path, &meta) {
            return;
        }
        let mut perms = meta.permissions();
        perms.set_readonly(true);
        let _ = fs::set_permissions(path, perms);
    }
}

#[cfg(not(windows))]
fn restore_readonly_if_windows(_path: &Path) {}

#[cfg(windows)]
fn clear_readonly_recursive_if_windows(root: &Path) -> Vec<PathBuf> {
    let mut cleared = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(p) = stack.pop() {
        if clear_readonly_if_windows(&p) {
            cleared.push(p.clone());
        }
        if let Ok(meta) = fs::symlink_metadata(&p) {
            if meta.file_type().is_dir() && !is_symlink_or_junction_at(&p, &meta) {
                if let Ok(rd) = fs::read_dir(&p) {
                    for entry in rd.flatten() {
                        stack.push(entry.path());
                    }
                }
            }
        }
    }
    cleared
}

#[cfg(not(windows))]
fn clear_readonly_recursive_if_windows(_root: &Path) -> Vec<PathBuf> {
    Vec::new()
}
