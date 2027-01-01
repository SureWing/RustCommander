//! Filesystem and OS action executors (runs off the UI thread).

use std::path::PathBuf;

use rc_platform::{ClipboardFiles, ClipboardOp, DriveInfo, SendToKind, SendToTarget};
use rc_vfs::{EntryKind, FileEntry, FileFlags, FileSystem, LocalFs, ReadDirOptions, VfsPath};

pub async fn load_dir(
    path: VfsPath,
    include_hidden: bool,
    virtual_entries: Option<Vec<FileEntry>>,
) -> Result<Vec<FileEntry>, String> {
    match &path {
        VfsPath::Drives => {
            blocking(|| {
                rc_platform::list_drives()
                    .into_iter()
                    .map(|d| FileEntry {
                        name: d.label.clone(),
                        stem: d.label,
                        extension: String::new(),
                        path: d.path,
                        kind: EntryKind::Dir,
                        // Match `sort_drives_entries` (`SortField::Size` sorts by `free_bytes`).
                        size: d.free_bytes.unwrap_or(0),
                        modified: None,
                        created: None,
                        accessed: None,
                        unix_mode: None,
                        flags: FileFlags::empty(),
                    })
                    .collect()
            })
            .await
        }
        VfsPath::VirtualList { .. } => Ok(virtual_entries.unwrap_or_default()),
        VfsPath::Local(_) => LocalFs::new()
            .read_dir(&path, ReadDirOptions { include_hidden })
            .await
            .map_err(|e| e.to_string()),
    }
}

pub async fn load_drives() -> Vec<DriveInfo> {
    match blocking(rc_platform::list_drives).await {
        Ok(list) => list,
        Err(err) => {
            tracing::error!(error = %err, "load_drives worker failed");
            Vec::new()
        }
    }
}

pub async fn open_with_system(path: PathBuf) -> Result<(), String> {
    blocking(move || rc_platform::open_default(&path).map_err(|e| e.to_string())).await?
}

pub async fn open_url(url: String) -> Result<(), String> {
    blocking(move || rc_platform::open_url(&url).map_err(|e| e.to_string())).await?
}

pub async fn open_terminal(dir: PathBuf, custom_terminal: Option<String>) -> Result<(), String> {
    blocking(move || {
        rc_platform::open_terminal_at(&dir, custom_terminal.as_deref()).map_err(|e| e.to_string())
    })
    .await?
}

pub async fn reveal_in_system(path: PathBuf) -> Result<(), String> {
    blocking(move || rc_platform::reveal_in_system_explorer(&path).map_err(|e| e.to_string()))
        .await?
}

/// Returns `true` if `a` and `b` refer to the exact same directory entry on disk.
#[cfg(unix)]
fn is_same_fs_entry(a: &std::path::Path, b: &std::path::Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::symlink_metadata(a), std::fs::symlink_metadata(b)) {
        (Ok(ma), Ok(mb)) => ma.dev() == mb.dev() && ma.ino() == mb.ino(),
        _ => false,
    }
}

#[cfg(windows)]
fn is_same_fs_entry(a: &std::path::Path, b: &std::path::Path) -> bool {
    // Compare Unicode case-folded names after stripping extended-length prefixes.
    let na = rc_vfs::strip_extended_path_prefix(&a.to_string_lossy()).to_lowercase();
    let nb = rc_vfs::strip_extended_path_prefix(&b.to_string_lossy()).to_lowercase();
    na == nb
}

#[cfg(not(any(unix, windows)))]
fn is_same_fs_entry(a: &std::path::Path, b: &std::path::Path) -> bool {
    a == b
}

pub async fn rename_item(target: PathBuf, new_name: String) -> Result<PathBuf, String> {
    crate::state::validate_item_name(&new_name).map_err(|e| e.to_string())?;
    let dst = target
        .parent()
        .map(|p| p.join(&new_name))
        .ok_or_else(|| "cannot determine parent directory".to_string())?;
    let dst_ret = dst.clone();
    blocking(move || {
        if target == dst {
            return Ok(dst);
        }
        let target_norm = rc_vfs::normalize_long_path(&target);
        let dst_norm = rc_vfs::normalize_long_path(&dst);
        // Use `symlink_metadata` so broken symlinks at `dst` are never silently overwritten.
        if std::fs::symlink_metadata(&dst_norm).is_ok()
            && !is_same_fs_entry(&target_norm, &dst_norm)
        {
            return Err(format!("Destination already exists: {}", dst.display()));
        }
        std::fs::rename(&target_norm, &dst_norm).map_err(|e| e.to_string())?;
        Ok(dst_ret)
    })
    .await?
}

pub async fn create_item(parent: PathBuf, name: String, is_dir: bool) -> Result<PathBuf, String> {
    crate::state::validate_item_name(&name).map_err(|e| e.to_string())?;
    let dst = parent.join(&name);
    let dst_ret = dst.clone();
    blocking(move || {
        let dst_norm = rc_vfs::normalize_long_path(&dst);
        if is_dir {
            std::fs::create_dir(&dst_norm).map_err(|e| e.to_string())?;
        } else {
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&dst_norm)
                .map_err(|e| e.to_string())?;
        }
        Ok(dst_ret)
    })
    .await?
}

/// Remove a single path permanently, clearing read-only attributes via `rc_vfs` helpers
/// and handling Windows directory symlinks/junctions with `remove_dir`.
fn remove_path_permanent(norm: &std::path::Path) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(norm)?;
    let is_reparse = rc_vfs::is_symlink_or_junction_at(norm, &meta);
    if is_reparse {
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
            if (meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY) != 0 {
                return std::fs::remove_dir(norm);
            }
        }
        return std::fs::remove_file(norm);
    }
    if meta.file_type().is_dir() {
        clear_readonly_and_remove_dir_all(norm)
    } else {
        clear_readonly_and_remove_file(norm)
    }
}

fn clear_readonly_and_remove_file(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        #[cfg(windows)]
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            if let Ok(meta) = std::fs::symlink_metadata(path) {
                let mut perms = meta.permissions();
                if perms.readonly() {
                    perms.set_readonly(false);
                    let _ = std::fs::set_permissions(path, perms);
                }
            }
            std::fs::remove_file(path)
        }
        Err(e) => Err(e),
    }
}

fn clear_readonly_and_remove_dir_all(root: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(root) {
        Ok(()) => Ok(()),
        #[cfg(windows)]
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            clear_readonly_recursive(root);
            std::fs::remove_dir_all(root)
        }
        Err(e) => Err(e),
    }
}

#[cfg(windows)]
fn clear_readonly_recursive(dir: &std::path::Path) {
    if let Ok(meta) = std::fs::symlink_metadata(dir) {
        let mut perms = meta.permissions();
        if perms.readonly() {
            perms.set_readonly(false);
            let _ = std::fs::set_permissions(dir, perms);
        }
        if rc_vfs::is_symlink_or_junction_at(dir, &meta) {
            return;
        }
    }
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Ok(m) = std::fs::symlink_metadata(&p) {
                let mut perms = m.permissions();
                if perms.readonly() {
                    perms.set_readonly(false);
                    let _ = std::fs::set_permissions(&p, perms);
                }
                if m.file_type().is_dir() && !rc_vfs::is_symlink_or_junction_at(&p, &m) {
                    clear_readonly_recursive(&p);
                }
            }
        }
    }
}

/// Returns `(succeeded_paths, error_message, is_error)`.
pub async fn delete_paths(
    paths: Vec<PathBuf>,
    permanent: bool,
) -> (Vec<PathBuf>, Option<String>, bool) {
    let res = blocking(move || {
        let mut succeeded = Vec::new();
        let mut errs = Vec::new();
        if permanent {
            for p in paths {
                let norm = rc_vfs::normalize_long_path(&p);
                match remove_path_permanent(&norm) {
                    Ok(()) => succeeded.push(p),
                    Err(e) => errs.push(format!("{}: {e}", p.display())),
                }
            }
        } else {
            // Trash each item individually so partial failures still report accurately.
            for p in paths {
                match rc_platform::trash_paths(std::slice::from_ref(&p)) {
                    Ok(()) => succeeded.push(p),
                    Err(e) => errs.push(format!("{}: {e}", p.display())),
                }
            }
        }
        if errs.is_empty() {
            (succeeded, None, false)
        } else {
            (succeeded, Some(errs.join("\n")), true)
        }
    })
    .await;
    res.unwrap_or_else(|e| (Vec::new(), Some(e), true))
}

pub async fn prune_cut_paths(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    match blocking(move || {
        candidates
            .into_iter()
            // Use `symlink_metadata` so existing broken symlinks are not falsely pruned.
            .filter(|p| std::fs::symlink_metadata(rc_vfs::normalize_long_path(p)).is_err())
            .collect()
    })
    .await
    {
        Ok(stale) => stale,
        Err(err) => {
            tracing::error!(error = %err, "prune_cut_paths worker failed");
            Vec::new()
        }
    }
}

pub async fn write_clipboard(paths: Vec<PathBuf>, op: ClipboardOp) -> Result<(), String> {
    let files = ClipboardFiles { op, paths };
    blocking(move || rc_platform::write_file_clipboard(&files).map_err(|e| e.to_string())).await?
}

pub async fn read_clipboard() -> Result<ClipboardFiles, String> {
    blocking(|| {
        rc_platform::read_file_clipboard()
            .map_err(|e| e.to_string())?
            .ok_or_else(|| "Clipboard does not contain files".to_string())
    })
    .await?
}

pub async fn list_sendto() -> Vec<SendToTarget> {
    match blocking(rc_platform::list_sendto_targets).await {
        Ok(list) => list,
        Err(err) => {
            tracing::error!(error = %err, "list_sendto worker failed");
            Vec::new()
        }
    }
}

pub async fn invoke_sendto_app(target: SendToTarget, paths: Vec<PathBuf>) -> (String, bool) {
    let label = target.display_name.clone();
    let target_path = target.path.clone();
    match target.kind {
        SendToKind::DesktopShortcut => {
            match blocking(move || rc_platform::create_desktop_shortcuts(&paths)).await {
                Ok(Ok(())) => ("Created desktop shortcut(s)".to_string(), false),
                Ok(Err(e)) => (e.to_string(), true),
                Err(e) => (e, true),
            }
        }
        _ => {
            match blocking(move || rc_platform::launch_sendto_target(&target_path, &paths)).await {
                Ok(Ok(())) => (format!("Sent to {label}"), false),
                Ok(Err(e)) => (e.to_string(), true),
                Err(e) => (e, true),
            }
        }
    }
}

pub async fn open_sendto_folder() -> Result<(), String> {
    blocking(|| {
        let dir = rc_platform::sendto_folder_path()
            .ok_or_else(|| "SendTo folder unavailable".to_string())?;
        rc_platform::open_default(&dir).map_err(|e| e.to_string())
    })
    .await?
}

pub async fn check_default_fm() -> bool {
    match blocking(rc_platform::is_default_file_manager).await {
        Ok(active) => active,
        Err(err) => {
            tracing::error!(error = %err, "check_default_fm worker failed");
            false
        }
    }
}

pub async fn enable_default_fm() -> (Option<bool>, Option<String>, bool) {
    match blocking(|| {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        rc_platform::set_default_file_manager(&exe).map_err(|e| e.to_string())
    })
    .await
    {
        Ok(Ok(())) => (
            Some(true),
            Some("Enabled as default file manager".into()),
            false,
        ),
        Ok(Err(e)) => {
            let cur = blocking(rc_platform::is_default_file_manager).await.ok();
            (cur, Some(e), true)
        }
        Err(e) => (None, Some(e), true),
    }
}

pub async fn restore_default_fm() -> (Option<bool>, Option<String>, bool) {
    match blocking(|| rc_platform::restore_default_file_manager().map_err(|e| e.to_string())).await
    {
        Ok(Ok(())) => (
            Some(false),
            Some("Restored system default file manager".into()),
            false,
        ),
        Ok(Err(e)) => {
            let cur = blocking(rc_platform::is_default_file_manager).await.ok();
            (cur, Some(e), true)
        }
        Err(e) => (None, Some(e), true),
    }
}

pub async fn resolve_incoming_instance(
    msg: rc_platform::InstanceMessage,
) -> crate::state::BackendEvent {
    let items = blocking(move || {
        let cwd = std::env::current_dir().ok();
        let mut out = Vec::with_capacity(msg.paths.len());
        for raw in msg.paths {
            let text = raw.to_string_lossy();
            if text.eq_ignore_ascii_case("drives:")
                || text.eq_ignore_ascii_case("this pc")
                || text == "此电脑"
            {
                out.push((VfsPath::Drives, None, false));
                continue;
            }
            let abs = if raw.is_relative() {
                cwd.as_ref().map(|c| c.join(&raw)).unwrap_or(raw)
            } else {
                raw
            };
            if msg.select && abs.is_file() {
                let parent = abs
                    .parent()
                    .map(std::path::Path::to_path_buf)
                    .unwrap_or_else(|| abs.clone());
                let name = abs.file_name().map(|n| n.to_string_lossy().into_owned());
                out.push((VfsPath::Local(parent), name, true));
            } else {
                out.push((VfsPath::Local(abs), None, false));
            }
        }
        out
    })
    .await
    .unwrap_or_default();
    crate::state::BackendEvent::IncomingInstanceResolved {
        items,
        new_tab: msg.new_tab,
    }
}

pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}
