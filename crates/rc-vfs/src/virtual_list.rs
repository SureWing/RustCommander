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

    pub fn retain_ids(&self, active_ids: &std::collections::HashSet<String>) {
        if let Ok(mut guard) = self.lists.write() {
            guard.retain(|id, _| active_ids.contains(id));
        }
    }

    pub fn rename_in_memory(&self, from: &Path, to: &Path) {
        let new_name = to
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if let Ok(mut guard) = self.lists.write() {
            for entries in guard.values_mut() {
                for entry in entries.iter_mut() {
                    if path_eq_platform(&entry.path, from) {
                        entry.path = to.to_path_buf();
                        let (stem, ext) = crate::split_name_ext(&new_name, entry.is_dir());
                        entry.name = new_name.clone();
                        entry.stem = stem;
                        entry.extension = ext;
                    } else if let Ok(rel) = strip_prefix_platform(&entry.path, from) {
                        entry.path = to.join(rel);
                    }
                }
            }
        }
    }

    pub fn remove_in_memory(&self, paths: &[std::path::PathBuf]) {
        if paths.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.lists.write() {
            for entries in guard.values_mut() {
                entries.retain(|e| {
                    !paths.iter().any(|p| {
                        path_eq_platform(&e.path, p) || path_starts_with_platform(&e.path, p)
                    })
                });
            }
        }
    }
}

#[cfg(any(windows, test))]
fn normalize_windows_key(raw: &str) -> String {
    let stripped = crate::local::strip_extended_path_prefix(raw);
    stripped
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

#[cfg(any(windows, test))]
fn strip_windows_prefix_str(path_raw: &str, prefix_raw: &str) -> Option<String> {
    let p = crate::local::strip_extended_path_prefix(path_raw).replace('/', "\\");
    let pre = crate::local::strip_extended_path_prefix(prefix_raw).replace('/', "\\");
    let pre_trimmed = pre.trim_end_matches('\\');
    if pre_trimmed.is_empty() {
        return None;
    }
    let p_segs: Vec<&str> = p.split('\\').collect();
    let pre_segs: Vec<&str> = pre_trimmed.split('\\').collect();
    if p_segs.len() <= pre_segs.len() {
        return None;
    }
    for (ps, pres) in p_segs.iter().zip(pre_segs.iter()) {
        if ps.to_lowercase() != pres.to_lowercase() {
            return None;
        }
    }
    let rest = p_segs[pre_segs.len()..].join("\\");
    if rest.is_empty() {
        None
    } else {
        Some(rest)
    }
}

fn path_eq_platform(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        normalize_windows_key(&a.to_string_lossy()) == normalize_windows_key(&b.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        a == b
    }
}

fn path_starts_with_platform(path: &Path, prefix: &Path) -> bool {
    #[cfg(windows)]
    {
        let p = normalize_windows_key(&path.to_string_lossy());
        let pre = normalize_windows_key(&prefix.to_string_lossy());
        !pre.is_empty() && (p == pre || p.starts_with(&format!("{pre}\\")))
    }
    #[cfg(not(windows))]
    {
        path.starts_with(prefix)
    }
}

fn strip_prefix_platform(path: &Path, prefix: &Path) -> Result<std::path::PathBuf, ()> {
    #[cfg(windows)]
    {
        strip_windows_prefix_str(&path.to_string_lossy(), &prefix.to_string_lossy())
            .map(std::path::PathBuf::from)
            .ok_or(())
    }
    #[cfg(not(windows))]
    {
        path.strip_prefix(prefix)
            .map(Path::to_path_buf)
            .map_err(|_| ())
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
        self.rename_in_memory(from, to);
        Ok(())
    }

    async fn remove_file(&self, path: &Path) -> Result<(), VfsError> {
        crate::LocalFs::new().remove_file(path).await?;
        self.remove_in_memory(&[path.to_path_buf()]);
        Ok(())
    }

    async fn remove_dir_all(&self, path: &Path) -> Result<(), VfsError> {
        crate::LocalFs::new().remove_dir_all(path).await?;
        self.remove_in_memory(&[path.to_path_buf()]);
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
    fn windows_prefix_strip_and_unicode_case_fold() {
        assert_eq!(
            crate::strip_extended_path_prefix(r"\\?\C:\Users\demo"),
            r"C:\Users\demo"
        );
        assert_eq!(
            crate::strip_extended_path_prefix(r"\\?\UNC\server\share\dir"),
            r"\\server\share\dir"
        );
        assert_eq!(
            normalize_windows_key(r"\\?\C:\Übung\"),
            normalize_windows_key(r"C:/übung")
        );
        assert_eq!(
            strip_windows_prefix_str(r"\\?\C:\Übung\sub\a.txt", r"C:\übung"),
            Some(r"sub\a.txt".to_string())
        );
        assert_eq!(
            strip_windows_prefix_str(r"\\?\UNC\Srv\Sh\Dir\a.txt", r"\\srv\sh"),
            Some(r"Dir\a.txt".to_string())
        );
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
