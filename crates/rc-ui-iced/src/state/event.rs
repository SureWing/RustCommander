//! Results of asynchronous work flowing back into the reducer.

use rc_core::PaneId;
use rc_vfs::{FileEntry, VfsPath};

#[derive(Debug, Clone)]
pub enum BackendEvent {
    DirLoaded {
        pane: PaneId,
        generation: u64,
        path: VfsPath,
        result: Result<Vec<FileEntry>, String>,
    },
    OpenFinished(Result<(), String>),
    // Planned: Transfer(TransferEvent), FsChanged(PathBuf), IncomingInstance(InstanceMessage),
    //          SearchProgress, QuickJumpResults, FolderSize, NativeIconReady ...
}
