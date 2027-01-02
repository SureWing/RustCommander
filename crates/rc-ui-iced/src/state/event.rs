//! Results of asynchronous work flowing back into the reducer.

use std::path::PathBuf;

use flume::Sender;
use rc_core::{
    ArchiveProgress, ConflictDecision, ConflictInfo, FolderSizeStats, PaneId, QuickJumpEngine,
    QuickJumpHit, SearchEvent, TransferProgress,
};
use rc_platform::{ClipboardFiles, DriveInfo, InstanceMessage, NativeIconData, SendToTarget};
use rc_vfs::{FileEntry, VfsPath};

use super::gesture::Point2;

#[derive(Debug, Clone)]
pub enum TransferEventMsg {
    Progress(TransferProgress),
    Conflict {
        info: ConflictInfo,
        respond: Sender<ConflictDecision>,
    },
    Finished(TransferProgress),
}

#[derive(Debug, Clone)]
pub enum BackendEvent {
    DirLoaded {
        pane: PaneId,
        generation: u64,
        path: VfsPath,
        result: Result<Vec<FileEntry>, String>,
    },
    DrivesLoaded(Vec<DriveInfo>),
    FsChanged(PathBuf),
    OpenFinished(Result<(), String>),
    RenameFinished {
        pane: PaneId,
        old_path: PathBuf,
        new_path: PathBuf,
        result: Result<(), String>,
    },
    CreateItemFinished {
        pane: PaneId,
        created_path: PathBuf,
        is_dir: bool,
        result: Result<(), String>,
    },
    DeleteFinished {
        pane: PaneId,
        succeeded: Vec<PathBuf>,
        message: Option<String>,
        is_error: bool,
    },
    ClipboardWritten {
        count: usize,
        result: Result<(), String>,
    },
    ClipboardPasted {
        dst_dir: PathBuf,
        result: Result<ClipboardFiles, String>,
    },
    PruneCutPaths(Vec<PathBuf>),
    Transfer {
        job_id: u64,
        event: TransferEventMsg,
    },
    ArchiveProgress {
        generation: u64,
        progress: ArchiveProgress,
    },
    ArchiveFinished {
        generation: u64,
        target_dir: PathBuf,
        output_path: Option<PathBuf>,
        message: String,
        is_error: bool,
        cancelled: bool,
    },
    Search {
        generation: u64,
        event: SearchEvent,
    },
    SearchEngineInfo {
        generation: u64,
        engine: QuickJumpEngine,
    },
    QuickJumpResults {
        generation: u64,
        hits: Vec<QuickJumpHit>,
        engine: QuickJumpEngine,
        done: bool,
    },
    FolderSizeProgress {
        generation: u64,
        stats: FolderSizeStats,
        done: bool,
        cancelled: bool,
    },
    PropsFolderSizeReady {
        generation: u64,
        path: PathBuf,
        size: Option<u64>,
    },
    NativeIconReady {
        key: String,
        data: Option<NativeIconData>,
    },
    NativeIconFailed {
        key: String,
    },
    NativePropertiesFallback {
        pane: PaneId,
        path: PathBuf,
    },
    SendToTargetsLoaded {
        pane: PaneId,
        paths: Vec<PathBuf>,
        targets: Vec<SendToTarget>,
        position: Point2,
    },
    SendToDone {
        message: String,
        is_error: bool,
    },
    DefaultFmStatus {
        active: Option<bool>,
        message: Option<String>,
        is_error: bool,
    },
    IncomingInstance(InstanceMessage),
    IncomingInstanceResolved {
        /// Each item is `(vfs_path, optional_select_name, is_explicit_select)`.
        items: Vec<(VfsPath, Option<String>, bool)>,
        new_tab: bool,
    },
    ToastClear {
        token: u64,
    },
    PersistFinished {
        /// Generation of the request this result belongs to.
        generation: u64,
        result: Result<(), String>,
    },
    ExternalDragFinished {
        result: rc_platform::ExternalDragResult,
        paths: Vec<PathBuf>,
    },
}
