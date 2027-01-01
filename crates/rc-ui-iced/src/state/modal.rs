//! Modal / overlay state machine (UI-agnostic).
//!
//! Exactly one modal is active at a time, mirroring legacy GPUI `ActiveModal` (all 18 variants).
//! Switching modals is centralized in `reducer::open_modal` so old background workers are
//! always cancelled cleanly.

use std::path::PathBuf;

use flume::Sender;
use rc_core::{
    AppConfig, ConflictDecision, ConflictInfo, FolderSizeStats, PaneId, QuickJumpEngine,
    QuickJumpHit, QuickJumpScope, SearchHit, TabColor, TabId,
};
use rc_platform::SendToTarget;
use rc_vfs::FileEntry;

use super::gesture::Point2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ContextMenuKind {
    Item { target: PathBuf, is_dir: bool },
    BlankArea,
    Tab { tab_index: usize },
    ColumnHeader,
}

#[derive(Debug, Clone)]
pub struct SettingsDraft {
    pub active_tab: usize, // 0 = fonts/theme, 1 = behavior/list, 2 = tools/render
    pub ui_font: String,
    pub list_font: String,
    pub everything_instance: String,
    pub custom_terminal: String,
    /// Snapshot captured when opening Settings so Cancel cleanly reverts live previews.
    pub initial_config: Box<AppConfig>,
}

#[derive(Debug, Default, Clone)]
pub enum ModalState {
    #[default]
    None,
    Conflict {
        info: ConflictInfo,
        respond: Sender<ConflictDecision>,
        apply_to_all: bool,
    },
    Search {
        root: String,
        name_query: String,
        content_query: String,
        hits: Vec<SearchHit>,
        searching: bool,
        scanned: usize,
        matched: usize,
        case_sensitive: bool,
        use_regex: bool,
        include_subdirs: bool,
        engine: Option<QuickJumpEngine>,
        error: Option<String>,
        selected_idx: usize,
    },
    QuickJump {
        query: String,
        scope: QuickJumpScope,
        hits: Vec<QuickJumpHit>,
        selected_idx: usize,
        searching: bool,
        engine: Option<QuickJumpEngine>,
        action_menu_open: bool,
        action_idx: usize,
    },
    Settings(SettingsDraft),
    Rename {
        pane: PaneId,
        target_path: PathBuf,
        is_dir: bool,
        text: String,
        stem_selected: bool,
        error: Option<String>,
    },
    NewItem {
        pane: PaneId,
        is_dir: bool,
        text: String,
        error: Option<String>,
    },
    AddressBar {
        pane: PaneId,
        text: String,
        error: Option<String>,
    },
    TabAlias {
        pane: PaneId,
        tab_id: TabId,
        text: String,
        color: TabColor,
    },
    Hotlist {
        new_label: String,
    },
    ContextMenu {
        pane: PaneId,
        kind: ContextMenuKind,
        position: Point2,
    },
    RightDragMenu {
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
        position: Point2,
    },
    ConfirmDelete {
        pane: PaneId,
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    About {
        active_tab: usize, // 0 = Info, 1 = Shortcuts
    },
    Properties {
        path: PathBuf,
        entry: FileEntry,
        folder_size: Option<u64>,
        measuring: bool,
    },
    FolderSize {
        targets: Vec<PathBuf>,
        display_label: String,
        stats: FolderSizeStats,
        calculating: bool,
        cancelled: bool,
    },
    TabDropMenu {
        source_pane: PaneId,
        source_index: usize,
        target_pane: PaneId,
        target_index: usize,
        position: Point2,
    },
    ConfirmCloseLockedTab {
        pane: PaneId,
        tab_id: TabId,
        title: String,
    },
    SendToMenu {
        pane: PaneId,
        paths: Vec<PathBuf>,
        targets: Vec<SendToTarget>,
        position: Point2,
    },
}

impl ModalState {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }

    pub fn is_menu(&self) -> bool {
        matches!(
            self,
            Self::ContextMenu { .. }
                | Self::RightDragMenu { .. }
                | Self::TabDropMenu { .. }
                | Self::SendToMenu { .. }
        )
    }
}
