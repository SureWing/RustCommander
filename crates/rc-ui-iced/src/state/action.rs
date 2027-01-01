//! User intents. Toolkit-independent: produced by views, keymap, menus, and subscriptions.
//!
//! Named `UiAction` to avoid colliding with `rc_core::keymap::Action`.

use std::path::PathBuf;

use rc_core::keymap::Action as KeymapAction;
use rc_core::{
    ColumnKind, ConflictChoice, DragButton, DragModifiers, ExtensionColumnMode, HitTestMode,
    Locale, PaneId, QuickJumpScope, SortField, SplitLayout, TabColor, TabLockMode, TabWidthMode,
    ThemeMode, TransferKind, WindowStartMode,
};
use rc_platform::{ClipboardOp, SendToTarget};
use rc_vfs::VfsPath;

use super::gesture::{DropTarget, Point2};
use super::modal::ContextMenuKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickJumpAction {
    Open,
    Locate,
    NewTab,
    OppositePane,
    CopyPath,
    OpenTerminal,
    RevealInSystem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModalKey {
    Escape,
    Enter,
    Tab,
    ArrowUp,
    ArrowDown,
    ArrowLeft,
    ArrowRight,
    F2,
}

#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    Noop,

    // ---- Pane focus & navigation ---------------------------------------------------
    ActivatePane(PaneId),
    SwitchActivePane,
    SwapPanes,
    SyncOppositeToActive,
    OpenDirInLeftFromRightCursor,
    OpenDirInRightFromLeftCursor,
    NavigatePane {
        pane: PaneId,
        path: VfsPath,
    },
    GoUp(PaneId),
    GoBack(PaneId),
    GoForward(PaneId),
    Refresh(PaneId),
    RefreshAll,
    MoveCursor {
        delta: isize,
        shift: bool,
    },
    CursorToStart {
        shift: bool,
    },
    CursorToEnd {
        shift: bool,
    },
    SetCursor {
        pane: PaneId,
        index: usize,
    },
    RowClicked {
        pane: PaneId,
        index: usize,
        ctrl: bool,
        shift: bool,
    },
    RowDoubleClicked {
        pane: PaneId,
        index: usize,
    },
    OpenCursor,
    OpenEntry {
        pane: PaneId,
        index: usize,
    },
    OpenSelectedWithSystem(PaneId),
    OpenTerminalAt(PaneId),
    RevealInSystem(PathBuf),
    OpenUrl(String),

    // ---- Quick filter & sort / view options ----------------------------------------
    SetQuickFilter {
        pane: PaneId,
        query: String,
    },
    AppendQuickFilterChar(char),
    PopQuickFilterChar,
    ClearQuickFilter(PaneId),
    FocusQuickFilter,
    SortBy {
        pane: PaneId,
        field: SortField,
    },
    ToggleHidden,
    CycleSplitLayout,
    SetSplitLayout(SplitLayout),
    ToggleSidebar,
    ToggleHitTestMode,
    ToggleExtensionMode,
    ToggleTheme,
    ToggleLocale,
    SetColumnVisible {
        pane: PaneId,
        col: ColumnKind,
        visible: bool,
    },
    MoveColumn {
        pane: PaneId,
        col: ColumnKind,
        target_slot: usize,
    },
    ResizeColumn {
        pane: PaneId,
        col: ColumnKind,
        width: f32,
    },
    SetSplitRatio(f32),

    // ---- Selection -----------------------------------------------------------------
    ToggleSelectAndAdvance,
    SelectAll,
    ClearSelection,

    // ---- Tabs ----------------------------------------------------------------------
    NewTab(PaneId),
    NewTabAt {
        pane: PaneId,
        path: VfsPath,
    },
    SelectTab {
        pane: PaneId,
        index: usize,
    },
    CycleTab {
        delta: isize,
    },
    RequestCloseTab {
        pane: PaneId,
        index: usize,
    },
    ForceCloseTabById {
        pane: PaneId,
        tab_id: rc_core::TabId,
    },
    CloseOtherTabs {
        pane: PaneId,
        keep_index: usize,
    },
    CloseTabsToRight {
        pane: PaneId,
        from_index: usize,
    },
    DuplicateTab {
        pane: PaneId,
        index: usize,
    },
    ReopenClosedTab(PaneId),
    ResetLockedTab(PaneId),
    SetTabLockMode {
        pane: PaneId,
        index: usize,
        mode: TabLockMode,
    },
    TransferTab {
        source_pane: PaneId,
        source_index: usize,
        target_pane: PaneId,
        target_index: usize,
        clone: bool,
    },
    OpenTabAliasModal {
        pane: PaneId,
        tab_id: rc_core::TabId,
    },
    SetTabAliasText(String),
    SetTabAliasColor(TabColor),
    SubmitTabAlias,

    // ---- File operations, transfer & archive ---------------------------------------
    CopyToOpposite,
    MoveToOpposite,
    StartTransfer {
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dst_dir: PathBuf,
    },
    CancelTransfer,
    PauseOrResumeTransfer,
    ConflictChoose(ConflictChoice),
    ConflictToggleApplyAll,
    RequestDelete {
        permanent: bool,
    },
    RequestDeletePaths {
        pane: PaneId,
        paths: Vec<PathBuf>,
        permanent: bool,
    },
    ConfirmDeleteExecute,
    ClipboardCopyOrCut(ClipboardOp),
    ClipboardPaste,
    CopyCurrentPath(PaneId),
    CopySmartPath,
    CompressToZip {
        pane: PaneId,
        target: PathBuf,
    },
    ExtractArchive {
        archive_path: PathBuf,
        into_subfolder: bool,
    },
    CancelArchive,

    // ---- Rename / NewItem / AddressBar ---------------------------------------------
    OpenRenameModal(PaneId),
    OpenRenameModalFor {
        pane: PaneId,
        target: PathBuf,
        is_dir: bool,
    },
    ToggleRenameStemSelection,
    OpenNewItemModal {
        pane: PaneId,
        is_dir: bool,
    },
    OpenAddressBar(PaneId),
    SetModalText(String),
    SubmitModal,

    // ---- Hotlist -------------------------------------------------------------------
    OpenHotlist,
    AddCurrentToHotlist(PaneId),
    AddHotlistItem {
        label: String,
        path: PathBuf,
    },
    RemoveHotlistItem(usize),
    JumpHotlistItem(usize),
    SetHotlistNewLabel(String),

    // ---- Search --------------------------------------------------------------------
    OpenSearch,
    SetSearchRoot(String),
    SetSearchName(String),
    SetSearchContent(String),
    ToggleSearchCaseSensitive,
    ToggleSearchRegex,
    ToggleSearchIncludeSubdirs,
    StartSearch,
    StopSearch,
    SelectSearchHit(usize),
    OpenSearchHit(usize),
    FeedSearchToPanel,

    // ---- QuickJump -----------------------------------------------------------------
    OpenQuickJump,
    SetQuickJumpQuery(String),
    SetQuickJumpScope(QuickJumpScope),
    SelectQuickJumpHit(usize),
    ToggleQuickJumpActionMenu,
    SelectQuickJumpAction(usize),
    ExecuteQuickJumpAction {
        hit_index: usize,
        action: QuickJumpAction,
    },

    // ---- FolderSize / Properties / About / Settings --------------------------------
    OpenFolderSize {
        pane: PaneId,
        targets: Option<Vec<PathBuf>>,
    },
    CancelFolderSize,
    OpenProperties {
        pane: PaneId,
        path: PathBuf,
    },
    OpenPropertiesForCursor(PaneId),
    OpenNativeProperties {
        pane: PaneId,
        paths: Vec<PathBuf>,
    },
    OpenAbout {
        tab: usize,
    },
    SetAboutTab(usize),
    OpenSettings,
    SetSettingsTab(usize),
    SetSettingsUiFont(String),
    SetSettingsUiFontSize(f32),
    SetSettingsListFont(String),
    SetSettingsListFontSize(f32),
    SetSettingsRowHeight(f32),
    SetSettingsTheme(ThemeMode),
    SetSettingsLocale(Locale),
    SetSettingsSplitLayout(SplitLayout),
    SetSettingsHitTestMode(HitTestMode),
    SetSettingsExtMode(ExtensionColumnMode),
    SetSettingsShowHidden(bool),
    SetSettingsDirsFirst(bool),
    SetSettingsShowSidebar(bool),
    SetSettingsConfirmTrashDelete(bool),
    SetSettingsUseNativeIcons(bool),
    SetSettingsTabWidthMode(TabWidthMode),
    SetSettingsTabFixedWidth(f32),
    SetSettingsTabMultiRow(bool),
    SetSettingsWindowStartMode(WindowStartMode),
    SetSettingsEverythingInstance(String),
    SetSettingsCustomTerminal(String),
    ResetSettingsDefaults,
    SettingsCancel,
    SettingsSave,
    EnableDefaultFm,
    RestoreDefaultFm,

    // ---- Context menu / SendTo / Native menu ---------------------------------------
    OpenContextMenu {
        pane: PaneId,
        kind: ContextMenuKind,
        position: Point2,
    },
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
    OpenNativeContextMenu {
        pane: PaneId,
        target: Option<PathBuf>,
        bg: bool,
        extended_verbs: bool,
    },

    // ---- Pointer gestures / DnD / Marquee ------------------------------------------
    GesturePressRow {
        pane: PaneId,
        index: usize,
        origin: Point2,
        button: DragButton,
        modifiers: DragModifiers,
    },
    GesturePressBlank {
        pane: PaneId,
        origin: Point2,
        origin_content_y: f32,
        modifiers: DragModifiers,
    },
    GestureStartTabDrag {
        source_pane: PaneId,
        source_index: usize,
        origin: Point2,
    },
    GestureStartSplitResize {
        origin_x: f32,
        origin_y: f32,
    },
    GestureStartColumnResize {
        pane: PaneId,
        col: ColumnKind,
        origin_x: f32,
    },
    GestureStartColumnDrag {
        pane: PaneId,
        col: ColumnKind,
        origin_x: f32,
    },
    GestureMove {
        position: Point2,
        content_y: Option<f32>,
        modifiers: DragModifiers,
    },
    GestureHoverDrop {
        target: Option<DropTarget>,
        modifiers: DragModifiers,
    },
    GestureHoverTab(Option<(PaneId, usize)>),
    GestureRelease {
        position: Point2,
        button: DragButton,
        modifiers: DragModifiers,
    },
    GestureCancel,
    GestureCursorLeftWindow(DragModifiers),
    ExternalFilesDropped {
        paths: Vec<PathBuf>,
        target_dir: PathBuf,
    },
    RightDragChoose {
        kind: Option<TransferKind>,
    },

    // ---- Modal / window lifecycle --------------------------------------------------
    /// Close an active context/drop menu before dispatching the wrapped action.
    MenuInvoke(Box<UiAction>),
    ModalKey(ModalKey),
    CloseModal,
    DismissToast,
    WindowResized {
        width: f32,
        height: f32,
    },
    WindowMoved {
        x: f32,
        y: f32,
    },
    WindowUnfocused,
    WindowCloseRequested,
    Quit,
}

impl UiAction {
    /// Convert a configurable `rc_core::keymap::Action` into a `UiAction`.
    pub fn from_keymap_action(action: KeymapAction, active: PaneId) -> Option<Self> {
        match action {
            KeymapAction::SwitchPane => Some(Self::SwitchActivePane),
            KeymapAction::CopyToOpposite => Some(Self::CopyToOpposite),
            KeymapAction::MoveToOpposite => Some(Self::MoveToOpposite),
            KeymapAction::NewFolder => Some(Self::OpenNewItemModal {
                pane: active,
                is_dir: true,
            }),
            KeymapAction::NewFile => Some(Self::OpenNewItemModal {
                pane: active,
                is_dir: false,
            }),
            KeymapAction::Rename => Some(Self::OpenRenameModal(active)),
            KeymapAction::DeleteTrash => Some(Self::RequestDelete { permanent: false }),
            KeymapAction::DeletePermanent => Some(Self::RequestDelete { permanent: true }),
            KeymapAction::SelectToggle => Some(Self::ToggleSelectAndAdvance),
            KeymapAction::SelectAll => Some(Self::SelectAll),
            KeymapAction::NavigateUp => Some(Self::GoUp(active)),
            KeymapAction::NavigateBack => Some(Self::GoBack(active)),
            KeymapAction::NavigateForward => Some(Self::GoForward(active)),
            KeymapAction::NewTab => Some(Self::NewTab(active)),
            KeymapAction::CloseTab => None, // requires active tab index resolved in reducer
            KeymapAction::ReopenClosedTab => Some(Self::ReopenClosedTab(active)),
            KeymapAction::ResetLockedTab => Some(Self::ResetLockedTab(active)),
            KeymapAction::ToggleHidden => Some(Self::ToggleHidden),
            KeymapAction::FocusQuickFilter => Some(Self::FocusQuickFilter),
            KeymapAction::ClearQuickFilter => Some(Self::ClearQuickFilter(active)),
            KeymapAction::OpenSearch => Some(Self::OpenSearch),
            KeymapAction::OpenHotlist => Some(Self::OpenHotlist),
            KeymapAction::CopyClipboard => Some(Self::ClipboardCopyOrCut(ClipboardOp::Copy)),
            KeymapAction::CutClipboard => Some(Self::ClipboardCopyOrCut(ClipboardOp::Cut)),
            KeymapAction::PasteClipboard => Some(Self::ClipboardPaste),
            KeymapAction::Refresh => Some(Self::Refresh(active)),
            KeymapAction::CycleSplitLayout => Some(Self::CycleSplitLayout),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_action_maps_supported_variants() {
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::SwitchPane, PaneId::Left),
            Some(UiAction::SwitchActivePane)
        );
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::NavigateUp, PaneId::Right),
            Some(UiAction::GoUp(PaneId::Right))
        );
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::Refresh, PaneId::Right),
            Some(UiAction::Refresh(PaneId::Right))
        );
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::CopyToOpposite, PaneId::Left),
            Some(UiAction::CopyToOpposite)
        );
    }
}
