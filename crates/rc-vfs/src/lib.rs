use std::path::{Path, PathBuf};
use std::time::SystemTime;

use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub mod local;
pub mod virtual_list;

pub use local::{
    is_symlink_or_junction, is_symlink_or_junction_at, normalize_long_path, paths_equal, same_parent,
    strip_extended_path_prefix, LocalFs,
};
pub use virtual_list::VirtualListFs;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VfsPath {
    Local(PathBuf),
    Drives,
    VirtualList { id: String, title: String },
}

impl VfsPath {
    pub fn as_local(&self) -> Option<&Path> {
        match self {
            Self::Local(p) => Some(p.as_path()),
            Self::Drives | Self::VirtualList { .. } => None,
        }
    }

    pub fn display_name(&self) -> String {
        match self {
            Self::Local(p) => p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| p.to_string_lossy().into_owned()),
            Self::Drives => "This PC".to_string(),
            Self::VirtualList { title, .. } => title.clone(),
        }
    }

    pub fn display_path(&self) -> String {
        match self {
            Self::Local(p) => p.to_string_lossy().into_owned(),
            Self::Drives => "computer://".to_string(),
            Self::VirtualList { title, .. } => format!("search://{title}"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EntryKind {
    File,
    Dir,
    SymlinkFile,
    SymlinkDir,
    Other,
}

impl EntryKind {
    pub fn is_dir(self) -> bool {
        matches!(self, Self::Dir | Self::SymlinkDir)
    }

    pub fn is_symlink(self) -> bool {
        matches!(self, Self::SymlinkFile | Self::SymlinkDir)
    }
}

bitflags! {
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
    pub struct FileFlags: u32 {
        const HIDDEN = 1 << 0;
        const SYSTEM = 1 << 1;
        const READONLY = 1 << 2;
        const SYMLINK = 1 << 3;
        const CLOUD_PLACEHOLDER = 1 << 4;
        const ARCHIVE = 1 << 5;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub stem: String,
    pub extension: String,
    pub path: PathBuf,
    pub kind: EntryKind,
    pub size: u64,
    pub modified: Option<SystemTime>,
    pub created: Option<SystemTime>,
    pub accessed: Option<SystemTime>,
    pub unix_mode: Option<u32>,
    pub flags: FileFlags,
}

impl FileEntry {
    pub fn is_dir(&self) -> bool {
        self.kind.is_dir()
    }

    pub fn is_hidden(&self) -> bool {
        self.flags.contains(FileFlags::HIDDEN)
    }

    pub fn is_cloud_placeholder(&self) -> bool {
        self.flags.contains(FileFlags::CLOUD_PLACEHOLDER)
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ReadDirOptions {
    pub include_hidden: bool,
}

#[derive(Debug, Error)]
pub enum VfsError {
    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("unsupported VFS operation for path: {0}")]
    Unsupported(String),
    #[error("virtual list not found: {0}")]
    NotFound(String),
    #[error("task join error: {0}")]
    Join(String),
}

impl VfsError {
    pub fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}

/// Split filename into (stem, extension) respecting dotfiles and directories.
pub fn split_name_ext(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (name.to_string(), String::new());
    }
    match name.rfind('.') {
        Some(idx) if idx > 0 && idx + 1 < name.len() => {
            (name[..idx].to_string(), name[idx + 1..].to_string())
        }
        _ => (name.to_string(), String::new()),
    }
}

#[allow(async_fn_in_trait)]
pub trait FileSystem: Send + Sync {
    async fn read_dir(
        &self,
        path: &VfsPath,
        opts: ReadDirOptions,
    ) -> Result<Vec<FileEntry>, VfsError>;
    async fn stat(&self, path: &Path) -> Result<FileEntry, VfsError>;
    async fn create_dir(&self, path: &Path) -> Result<(), VfsError>;
    async fn create_file(&self, path: &Path) -> Result<(), VfsError>;
    async fn rename(&self, from: &Path, to: &Path) -> Result<(), VfsError>;
    async fn remove_file(&self, path: &Path) -> Result<(), VfsError>;
    async fn remove_dir_all(&self, path: &Path) -> Result<(), VfsError>;
}
