//! Side effects requested by the reducer. Executed by `services::run` (I/O) or by
//! `app.rs` (view-only effects such as scrolling, focus, aborting tasks, native bridges).

use std::path::PathBuf;

use flume::Sender;
use rc_core::{
    AppConfig, ArchiveFormat, ConflictDecision, HotlistConfig, KeymapConfig, Locale, PaneId,
    PersistedTabs, PortablePaths, QuickJumpScope, SearchQuery, TabColor, TransferKind,
};
use rc_platform::{ClipboardOp, SendToTarget};
use rc_vfs::VfsPath;

use super::gesture::Point2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WorkerKey {
    Search,
    QuickJump,
    FolderSize,
    PropsMeasure,
    Archive,
    Transfer(u64),
    Toast,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalFocusTarget {
    ModalTextInput,
    QuickJumpInput,
    SearchNameInput,
    QuickFilterInput,
    MainWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEffect {
    EnsureCursorVisible(PaneId),
    ScrollToTop(PaneId),
    SwapViewports,
    Focus(ModalFocusTarget),
    SelectRange {
        target: ModalFocusTarget,
        start: usize,
        end: usize,
    },
    Quit,
}

#[derive(Debug, Clone)]
pub enum Effect {
    // ---- Filesystem / navigation ---------------------------------------------------
    LoadDir {
        pane: PaneId,
        generation: u64,
        path: VfsPath,
        include_hidden: bool,
    },
    LoadDrives,
    WatchDirs(Vec<PathBuf>),
    OpenWithSystem(PathBuf),
    OpenUrl(String),
    OpenTerminal(PathBuf),
    RevealInSystem(PathBuf),
    RenameItem {
        pane: PaneId,
        target: PathBuf,
        new_name: String,
    },
    CreateItem {
        pane: PaneId,
        parent: PathBuf,
        name: String,
        is_dir: bool,
    },
    DeletePaths {
        pane: PaneId,
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    PruneCutPaths(Vec<PathBuf>),

    // ---- Clipboard -----------------------------------------------------------------
    CopyToClipboard {
        paths: Vec<PathBuf>,
        op: ClipboardOp,
    },
    ReadClipboardAndPaste {
        dst_dir: PathBuf,
    },
    CopyTextToClipboard(String),

    // ---- Transfer & archive --------------------------------------------------------
    StartTransfer {
        job_id: u64,
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dst_dir: PathBuf,
    },
    RespondConflict {
        respond: Sender<ConflictDecision>,
        decision: ConflictDecision,
    },
    StartCompressZip {
        generation: u64,
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
    },
    StartExtractArchive {
        generation: u64,
        archive_path: PathBuf,
        refresh_dir: PathBuf,
        into_subfolder: bool,
        locale: Locale,
        format: ArchiveFormat,
    },

    // ---- Search / QuickJump / FolderSize / Properties ------------------------------
    StartSearch {
        generation: u64,
        query: SearchQuery,
        everything_instance: Option<String>,
    },
    StartQuickJump {
        generation: u64,
        query: String,
        scope: QuickJumpScope,
        current_dir: Option<PathBuf>,
        everything_instance: Option<String>,
        hotlist_paths: Vec<PathBuf>,
        recent_paths: Vec<PathBuf>,
    },
    StartFolderSize {
        generation: u64,
        targets: Vec<PathBuf>,
    },
    MeasurePropsFolder {
        generation: u64,
        path: PathBuf,
    },

    // ---- Icons ---------------------------------------------------------------------
    RequestNativeIcons(Vec<(String, PathBuf, bool, String)>),

    // ---- SendTo / Default FM / Native OS bridges -----------------------------------
    OpenSendToMenu {
        pane: PaneId,
        paths: Vec<PathBuf>,
        position: Point2,
    },
    InvokeSendTo {
        target: SendToTarget,
        paths: Vec<PathBuf>,
    },
    OpenSendToFolder,
    CheckDefaultFm,
    EnableDefaultFm,
    RestoreDefaultFm,
    NativeContextMenu {
        paths: Vec<PathBuf>,
        bg_dir: Option<PathBuf>,
        extended_verbs: bool,
    },
    NativeProperties {
        pane: PaneId,
        paths: Vec<PathBuf>,
    },
    StartExternalDrag {
        paths: Vec<PathBuf>,
        allow_move: bool,
    },
    BringWindowToFront,

    // ---- Persistence & timers ------------------------------------------------------
    PersistState {
        /// Generation of this snapshot. The result is only acted upon when it
        /// is still the newest issued request.
        generation: u64,
        paths: PortablePaths,
        config: Box<AppConfig>,
        hotlist: Box<HotlistConfig>,
        keymap: Box<KeymapConfig>,
        tabs: Box<PersistedTabs>,
    },
    ScheduleToastClear {
        token: u64,
        delay_ms: u64,
    },

    // ---- Cancellation & UI-only ----------------------------------------------------
    CancelWorker(WorkerKey),
    SetTabColorHint(TabColor),
    Ui(UiEffect),
}
