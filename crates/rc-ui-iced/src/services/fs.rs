use std::path::PathBuf;

use rc_vfs::{EntryKind, FileEntry, FileFlags, FileSystem, LocalFs, ReadDirOptions, VfsPath};

/// List a pane location. Runs on iced's tokio executor (feature `tokio`).
pub async fn load_dir(path: VfsPath, include_hidden: bool) -> Result<Vec<FileEntry>, String> {
    match &path {
        // Drive enumeration may block on offline network mounts -> keep it off the UI thread.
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
        // TODO(M3): search-result virtual lists via rc_vfs::VirtualListFs.
        VfsPath::VirtualList { .. } => Err("virtual lists are not implemented yet".into()),
        VfsPath::Local(_) => LocalFs::new()
            .read_dir(&path, ReadDirOptions { include_hidden })
            .await
            .map_err(|e| e.to_string()),
    }
}

pub async fn open_with_system(path: PathBuf) -> Result<(), String> {
    blocking(move || rc_platform::open_default(&path).map_err(|e| e.to_string())).await?
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| e.to_string())
}
