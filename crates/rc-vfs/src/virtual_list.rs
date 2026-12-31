use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, RwLock};

use crate::{FileEntry, FileSystem, ReadDirOptions, VfsError, VfsPath};

/// In-memory registry backing Total Commander's "Feed to Listbox" virtual views.
#[derive(Debug, Clone, Default)]
pub struct VirtualListFs {
    lists: Arc<RwLock<HashMap<String, Vec<FileEntry>>>>,
}

impl VirtualListFs {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, id: impl Into<String>, entries: Vec<FileEntry>) {
        if let Ok(mut guard) = self.lists.write() {
            guard.insert(id.into(), entries);
        }
    }

    pub fn get(&self, id: &str) -> Option<Vec<FileEntry>> {
        self.lists.read().ok()?.get(id).cloned()
    }

    pub fn remove(&self, id: &str) {
        if let Ok(mut guard) = self.lists.write() {
            guard.remove(id);
        }
    }
}

impl FileSystem for VirtualListFs {
    async fn read_dir(
        &self,
        path: &VfsPath,
        opts: ReadDirOptions,
    ) -> Result<Vec<FileEntry>, VfsError> {
        match path {
            VfsPath::VirtualList { id, .. } => {
                let items = self.get(id).ok_or_else(|| VfsError::NotFound(id.clone()))?;
                if opts.include_hidden {
                    Ok(items)
                } else {
                    Ok(items.into_iter().filter(|e| !e.is_hidden()).collect())
                }
            }
            VfsPath::Local(_) | VfsPath::Drives => Err(VfsError::Unsupported(path.display_path())),
        }
    }

    async fn stat(&self, path: &Path) -> Result<FileEntry, VfsError> {
        crate::LocalFs::new().stat(path).await
    }

    async fn create_dir(&self, path: &Path) -> Result<(), VfsError> {
        Err(VfsError::Unsupported(path.to_string_lossy().into_owned()))
    }

    async fn create_file(&self, path: &Path) -> Result<(), VfsError> {
        Err(VfsError::Unsupported(path.to_string_lossy().into_owned()))
    }

    async fn rename(&self, from: &Path, to: &Path) -> Result<(), VfsError> {
        crate::LocalFs::new().rename(from, to).await?;
        let new_name = to
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Ok(mut guard) = self.lists.write() {
            for entries in guard.values_mut() {
                for entry in entries.iter_mut() {
                    if entry.path == from {
                        entry.path = to.to_path_buf();
                        let (stem, ext) = crate::split_name_ext(&new_name, entry.is_dir());
                        entry.name = new_name.clone();
                        entry.stem = stem;
                        entry.extension = ext;
                    }
                }
            }
        }
        Ok(())
    }

    async fn remove_file(&self, path: &Path) -> Result<(), VfsError> {
        crate::LocalFs::new().remove_file(path).await?;
        if let Ok(mut guard) = self.lists.write() {
            for entries in guard.values_mut() {
                entries.retain(|e| e.path != path);
            }
        }
        Ok(())
    }

    async fn remove_dir_all(&self, path: &Path) -> Result<(), VfsError> {
        crate::LocalFs::new().remove_dir_all(path).await?;
        if let Ok(mut guard) = self.lists.write() {
            for entries in guard.values_mut() {
                entries.retain(|e| e.path != path && !e.path.starts_with(path));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::local::normalize_windows_path_str;
    use crate::{split_name_ext, EntryKind, FileFlags, LocalFs};

    #[test]
    fn split_name_ext_cases() {
        assert_eq!(
            split_name_ext("report.2026.pdf", false),
            ("report.2026".into(), "pdf".into())
        );
        assert_eq!(
            split_name_ext(".gitignore", false),
            (".gitignore".into(), String::new())
        );
        assert_eq!(split_name_ext("v1.2", true), ("v1.2".into(), String::new()));
    }

    #[test]
    fn windows_long_path_normalization() {
        let short = r"C:\Users\demo\file.txt";
        assert_eq!(normalize_windows_path_str(short), None);

        let long_drive = format!(r"C:\{}\file.txt", "a".repeat(250));
        assert_eq!(
            normalize_windows_path_str(&long_drive),
            Some(format!(r"\\?\{long_drive}"))
        );

        let long_unc = format!(r"\\server\share\{}\file.txt", "b".repeat(250));
        assert_eq!(
            normalize_windows_path_str(&long_unc),
            Some(format!(
                r"\\?\UNC\server\share\{}\file.txt",
                "b".repeat(250)
            ))
        );

        let already = format!(r"\\?\C:\{}\file.txt", "c".repeat(250));
        assert_eq!(normalize_windows_path_str(&already), None);
    }

    #[tokio::test]
    async fn local_fs_crud_and_hidden_filter() {
        let dir = tempfile::tempdir().unwrap();
        let fs = LocalFs::new();
        let sub = dir.path().join("sub");
        let file = dir.path().join("hello.txt");
        let hidden = dir.path().join(".secret");

        fs.create_dir(&sub).await.unwrap();
        fs.create_file(&file).await.unwrap();
        fs.create_file(&hidden).await.unwrap();

        let visible = fs
            .read_dir(
                &VfsPath::Local(dir.path().to_path_buf()),
                ReadDirOptions {
                    include_hidden: false,
                },
            )
            .await
            .unwrap();
        #[cfg(unix)]
        assert_eq!(visible.len(), 2);
        #[cfg(windows)]
        assert_eq!(visible.len(), 3); // `.secret` is not hidden on Windows without FILE_ATTRIBUTE_HIDDEN.

        let all = fs
            .read_dir(
                &VfsPath::Local(dir.path().to_path_buf()),
                ReadDirOptions {
                    include_hidden: true,
                },
            )
            .await
            .unwrap();
        assert_eq!(all.len(), 3);

        let renamed = dir.path().join("world.txt");
        fs.rename(&file, &renamed).await.unwrap();
        let st = fs.stat(&renamed).await.unwrap();
        assert_eq!(st.name, "world.txt");
        assert_eq!(st.extension, "txt");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn local_fs_detects_symlink_without_following() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real_dir");
        std::fs::create_dir(&target).unwrap();
        let link = dir.path().join("link_dir");
        std::os::unix::fs::symlink(&target, &link).unwrap();

        let st = LocalFs::new().stat(&link).await.unwrap();
        assert!(st.flags.contains(FileFlags::SYMLINK));
        assert_eq!(st.kind, EntryKind::SymlinkDir);
    }

    #[tokio::test]
    async fn virtual_list_round_trip() {
        let vfs = VirtualListFs::new();
        let entry = FileEntry {
            name: "a.rs".into(),
            stem: "a".into(),
            extension: "rs".into(),
            path: "/tmp/a.rs".into(),
            kind: EntryKind::File,
            size: 10,
            modified: None,
            created: None,
            accessed: None,
            unix_mode: None,
            flags: FileFlags::empty(),
        };
        vfs.insert("q1", vec![entry.clone()]);
        let got = vfs
            .read_dir(
                &VfsPath::VirtualList {
                    id: "q1".into(),
                    title: "Search".into(),
                },
                ReadDirOptions::default(),
            )
            .await
            .unwrap();
        assert_eq!(got, vec![entry]);
    }
}
