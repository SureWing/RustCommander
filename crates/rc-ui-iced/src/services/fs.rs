//! Filesystem and OS action executors (runs off the UI thread).

use std::path::PathBuf;

use rc_platform::{ClipboardFiles, ClipboardOp, DriveInfo, SendToTarget};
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
                        size: d.total_bytes.unwrap_or(0),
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
    blocking(rc_platform::list_drives).await.unwrap_or_default()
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

pub async fn rename_item(target: PathBuf, new_name: String) -> Result<PathBuf, String> {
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
        if dst_norm.exists() {
            let same_ci = target
                .file_name()
                .zip(dst.file_name())
                .is_some_and(|(a, b)| {
                    a.to_string_lossy()
                        .eq_ignore_ascii_case(&b.to_string_lossy())
                });
            if !same_ci {
                return Err(format!("Destination already exists: {}", dst.display()));
            }
        }
        std::fs::rename(&target_norm, &dst_norm).map_err(|e| e.to_string())?;
        Ok(dst_ret)
    })
    .await?
}

pub async fn create_item(parent: PathBuf, name: String, is_dir: bool) -> Result<PathBuf, String> {
    let dst = parent.join(&name);
    let dst_ret = dst.clone();
    blocking(move || {
        let dst_norm = rc_vfs::normalize_long_path(&dst);
        if dst_norm.exists() {
            return Err(format!("Already exists: {}", dst.display()));
        }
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

pub async fn delete_paths(paths: Vec<PathBuf>, permanent: bool) -> (Option<String>, bool) {
    let res = blocking(move || {
        if permanent {
            let mut errs = Vec::new();
            for p in &paths {
                let norm = rc_vfs::normalize_long_path(p);
                let meta = match std::fs::symlink_metadata(&norm) {
                    Ok(m) => m,
                    Err(e) => {
                        errs.push(format!("{}: {e}", p.display()));
                        continue;
                    }
                };
                let r = if meta.file_type().is_dir()
                    && !rc_vfs::is_symlink_or_junction_at(&norm, &meta)
                {
                    std::fs::remove_dir_all(&norm)
                } else {
                    std::fs::remove_file(&norm)
                };
                if let Err(e) = r {
                    errs.push(format!("{}: {e}", p.display()));
                }
            }
            if errs.is_empty() {
                (None, false)
            } else {
                (Some(errs.join("\n")), true)
            }
        } else {
            match rc_platform::trash_paths(&paths) {
                Ok(()) => (None, false),
                Err(e) => (Some(e.to_string()), true),
            }
        }
    })
    .await;
    res.unwrap_or_else(|e| (Some(e), true))
}

pub async fn prune_cut_paths(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    blocking(move || {
        candidates
            .into_iter()
            .filter(|p| !rc_vfs::normalize_long_path(p).exists())
            .collect()
    })
    .await
    .unwrap_or_default()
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
    blocking(rc_platform::list_sendto_targets)
        .await
        .unwrap_or_default()
}

pub async fn invoke_sendto(target: SendToTarget, paths: Vec<PathBuf>) -> (String, bool) {
    let label = target.display_name.clone();
    let target_path = target.path.clone();
    match blocking(move || rc_platform::launch_sendto_target(&target_path, &paths)).await {
        Ok(Ok(())) => (format!("Sent to {label}"), false),
        Ok(Err(e)) => (e.to_string(), true),
        Err(e) => (e, true),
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
    blocking(rc_platform::is_default_file_manager)
        .await
        .unwrap_or(false)
}

pub async fn enable_default_fm() -> (bool, Option<String>, bool) {
    match blocking(|| {
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        rc_platform::set_default_file_manager(&exe).map_err(|e| e.to_string())
    })
    .await
    {
        Ok(Ok(())) => (true, Some("Enabled as default file manager".into()), false),
        Ok(Err(e)) => (false, Some(e), true),
        Err(e) => (false, Some(e), true),
    }
}

pub async fn restore_default_fm() -> (bool, Option<String>, bool) {
    match blocking(|| rc_platform::restore_default_file_manager().map_err(|e| e.to_string())).await
    {
        Ok(Ok(())) => (
            false,
            Some("Restored system default file manager".into()),
            false,
        ),
        Ok(Err(e)) => (true, Some(e), true),
        Err(e) => (true, Some(e), true),
    }
}

pub async fn blocking<T: Send + 'static>(
    f: impl FnOnce() -> T + Send + 'static,
) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}
