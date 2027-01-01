//! Side effects requested by the reducer. Executed by `services::run` (I/O) or by
//! `app.rs` (view-only effects such as scrolling).

use std::path::PathBuf;

use rc_core::PaneId;
use rc_vfs::VfsPath;

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Read a directory (or the drives list) and answer with `BackendEvent::DirLoaded`.
    LoadDir {
        pane: PaneId,
        generation: u64,
        path: VfsPath,
        include_hidden: bool,
    },
    /// Open a file with the OS default handler.
    OpenWithSystem(PathBuf),
    /// Purely visual follow-up handled by the iced layer.
    Ui(UiEffect),
    // Planned: StartTransfer, CancelTransfer, WatchDirs, PersistConfig, PersistTabs,
    //          SearchStart, QuickJumpQuery, ComputeFolderSize, NativeContextMenu ...
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiEffect {
    EnsureCursorVisible(PaneId),
    ScrollToTop(PaneId),
}
