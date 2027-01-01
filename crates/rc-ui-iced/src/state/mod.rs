//! UI-agnostic application state ("presenter" layer).
//!
//! HARD RULE: nothing in `state/` may import or reference the UI toolkit.

pub mod action;
pub mod effect;
pub mod event;
pub mod generation;
pub mod gesture;
pub mod layout;
pub mod modal;
pub mod reducer;
pub mod selection;
pub mod transfer;

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rc_core::{
    t, AppConfig, DualPaneModel, HotlistConfig, KeymapConfig, Locale, PaneId, PaneState,
    PaneTabManager, PersistedTabs, PortablePaths, SortSpec, TabLockMode, TabState, TextKey,
};
use rc_platform::{DriveInfo, DriveKind};
use rc_vfs::{VfsPath, VirtualListFs};

pub use action::{ModalKey, QuickJumpAction, UiAction};
pub use effect::{Effect, ModalFocusTarget, UiEffect, WorkerKey};
pub use event::BackendEvent;
pub use generation::{PaneGenerations, WorkerGenerations};
pub use gesture::{DropTarget, GestureState, Point2};
pub use modal::{ContextMenuKind, ModalState, SettingsDraft};
pub use transfer::{
    ActiveArchiveState, ActiveTransferState, PendingConflict, QueuedTransfer, TransferState,
};

/// Everything needed to construct the initial [`AppState`]. Produced by `rc-app-iced`.
#[derive(Debug, Clone)]
pub struct StateInit {
    pub config: AppConfig,
    pub paths: PortablePaths,
    pub hotlist: HotlistConfig,
    pub keymap: KeymapConfig,
    pub tabs: PersistedTabs,
    pub initial_left: Option<PathBuf>,
    pub initial_right: Option<PathBuf>,
    pub initial_select: bool,
    pub persist_enabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToastState {
    pub message: String,
    pub is_error: bool,
    pub token: u64,
}

/// Root application state. Owned by `app::App`, mutated only by `reducer`.
#[derive(Debug)]
pub struct AppState {
    pub config: AppConfig,
    pub paths: PortablePaths,
    pub hotlist: HotlistConfig,
    pub keymap: KeymapConfig,
    pub model: DualPaneModel,
    pub virtual_lists: VirtualListFs,
    pub drives: Vec<DriveInfo>,
    pub generations: WorkerGenerations,
    pub modal: ModalState,
    pub gesture: GestureState,
    pub transfer: TransferState,
    pub cut_paths: HashSet<PathBuf>,
    pub toast: Option<ToastState>,
    pub status: Option<String>,
    pub default_fm_active: bool,
    pub persist_enabled: bool,
    pub last_loaded_path: (Option<VfsPath>, Option<VfsPath>),
    pub pending_select_cursor: (bool, bool),
    pub pending_cut_paths: Option<HashSet<PathBuf>>,
    pub quick_filter_open: (bool, bool),
    pub closing: bool,
    /// Counter for persist requests. Every issued snapshot carries the
    /// generation it was created with; results of older generations are stale
    /// and must not trigger a quit or an error toast.
    pub persist_generation: u64,
    pub window_size: (f32, f32),
}

impl AppState {
    pub fn new(init: StateInit) -> Self {
        let fallback = VfsPath::Local(default_start_dir());
        let StateInit {
            config,
            paths,
            hotlist,
            keymap,
            tabs,
            initial_left,
            initial_right,
            initial_select,
            persist_enabled,
        } = init;

        let make_pane = |persisted, active, initial: Option<PathBuf>| {
            let mut mgr = PaneTabManager::from_persisted(persisted, active, fallback.clone());
            if let Some(p) = initial {
                let target_dir = if initial_select && p.is_file() {
                    p.parent().map(Path::to_path_buf).unwrap_or(p)
                } else {
                    p
                };
                mgr.navigate(VfsPath::Local(target_dir));
            }
            PaneState::new(
                mgr,
                SortSpec {
                    dirs_first: config.dirs_first,
                    ..SortSpec::default()
                },
                config.show_hidden,
            )
        };
        let mut left = make_pane(tabs.left, tabs.left_active, initial_left.clone());
        let mut left_wants_select = false;
        if initial_select {
            if let Some(name) = initial_left
                .as_deref()
                .filter(|p| p.is_file())
                .and_then(|p| p.file_name())
                .map(|n| n.to_string_lossy().into_owned())
            {
                left.pending_cursor_name = Some(name);
                left_wants_select = true;
            }
        }
        let right = make_pane(tabs.right, tabs.right_active, initial_right);
        let model = DualPaneModel::new(left, right, config.split_layout);

        Self {
            config,
            paths,
            hotlist,
            keymap,
            model,
            virtual_lists: VirtualListFs::new(),
            drives: Vec::new(),
            generations: WorkerGenerations::default(),
            modal: ModalState::None,
            gesture: GestureState::Idle,
            transfer: TransferState::default(),
            cut_paths: HashSet::new(),
            toast: None,
            status: None,
            default_fm_active: false,
            persist_enabled,
            last_loaded_path: (None, None),
            pending_select_cursor: (left_wants_select, false),
            pending_cut_paths: None,
            quick_filter_open: (false, false),
            closing: false,
            persist_generation: 0,
            window_size: (1280.0, 800.0),
        }
    }

    pub fn pane(&self, id: PaneId) -> &PaneState {
        self.model.pane(id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> &mut PaneState {
        self.model.pane_mut(id)
    }

    pub fn is_quick_filter_visible(&self, id: PaneId) -> bool {
        let open = match id {
            PaneId::Left => self.quick_filter_open.0,
            PaneId::Right => self.quick_filter_open.1,
        };
        open || !self.pane(id).quick_filter().is_empty()
    }

    pub fn set_quick_filter_open(&mut self, id: PaneId, open: bool) {
        match id {
            PaneId::Left => self.quick_filter_open.0 = open,
            PaneId::Right => self.quick_filter_open.1 = open,
        }
    }

    /// Retain only virtual list snapshots still referenced by any open tab.
    ///
    /// Closed tabs can be reopened (`reopen_closed_tab`), and every tab keeps a
    /// back/forward stack, so those virtual lists must stay alive as well.
    pub fn retain_live_virtual_lists(&self) {
        let mut live = HashSet::new();
        let mut keep = |path: &VfsPath| {
            if let VfsPath::VirtualList { id, .. } = path {
                live.insert(id.clone());
            }
        };
        for p in [PaneId::Left, PaneId::Right] {
            let tabs = self.pane(p).tabs.tabs();
            for tab in tabs {
                keep(&tab.current_path);
                for path in tab.back_stack.iter().chain(tab.forward_stack.iter()) {
                    keep(path);
                }
            }
            for tab in self.pane(p).tabs.closed_history() {
                keep(&tab.current_path);
                for path in tab.back_stack.iter().chain(tab.forward_stack.iter()) {
                    keep(path);
                }
            }
        }
        self.virtual_lists.retain_ids(&live);
    }

    pub fn watched_dirs(&self) -> Vec<PathBuf> {
        let mut dirs = Vec::new();
        for p in [PaneId::Left, PaneId::Right] {
            if let Some(local) = self.pane(p).current_path().as_local() {
                if !dirs.iter().any(|d| d == local) {
                    dirs.push(local.to_path_buf());
                }
            }
        }
        dirs
    }

    pub fn persisted_tabs(&self) -> PersistedTabs {
        PersistedTabs {
            left: self.model.left.tabs.tabs().to_vec(),
            left_active: self.model.left.tabs.active_index(),
            right: self.model.right.tabs.tabs().to_vec(),
            right_active: self.model.right.tabs.active_index(),
        }
    }

    pub fn locale(&self) -> Locale {
        self.config.locale
    }
}

pub fn default_start_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}

pub fn localized_tab_title(tab: &TabState, locale: Locale) -> String {
    if let Some(alias) = tab.alias.as_deref().filter(|s| !s.is_empty()) {
        return alias.to_string();
    }
    let name_of = |p: &VfsPath| -> String {
        if matches!(p, VfsPath::Drives) {
            t(locale, TextKey::ThisPc).to_string()
        } else {
            p.display_name()
        }
    };
    if tab.lock_mode.is_locked() {
        if let Some(root) = &tab.locked_root {
            let root_name = name_of(root);
            if tab.lock_mode == TabLockMode::LockedAllowDirChange && tab.current_path != *root {
                return format!("{} ({})", root_name, name_of(&tab.current_path));
            }
            return root_name;
        }
    }
    name_of(&tab.current_path)
}

pub fn drive_kind_label(locale: Locale, kind: DriveKind) -> &'static str {
    match kind {
        DriveKind::Fixed => t(locale, TextKey::DriveKindFixed),
        DriveKind::Removable => t(locale, TextKey::DriveKindRemovable),
        DriveKind::Network => t(locale, TextKey::DriveKindNetwork),
        DriveKind::Optical => t(locale, TextKey::DriveKindOptical),
        DriveKind::RamDisk => t(locale, TextKey::DriveKindRamDisk),
        DriveKind::Root => t(locale, TextKey::DriveKindRoot),
        DriveKind::Unknown => t(locale, TextKey::DriveKindUnknown),
    }
}

pub fn validate_item_name(name: &str) -> Result<(), &'static str> {
    if name.is_empty() || name == "." || name == ".." {
        return Err("Invalid name");
    }
    if name.contains('/') || name.contains('\\') || name.contains('\0') {
        return Err("Name cannot contain path separators");
    }
    if cfg!(windows) {
        if name
            .chars()
            .any(|c| matches!(c, '<' | '>' | ':' | '"' | '|' | '?' | '*'))
            || name.ends_with('.')
            || name.ends_with(' ')
        {
            return Err("Name contains invalid Windows characters");
        }
        let stem = name.split('.').next().unwrap_or(name).to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        ) {
            return Err("Name is reserved by Windows");
        }
    }
    Ok(())
}

pub fn expand_address_input(raw: &str) -> String {
    let trimmed = raw.trim();
    let unquoted = if trimmed.len() >= 2
        && ((trimmed.starts_with('"') && trimmed.ends_with('"'))
            || (trimmed.starts_with('\'') && trimmed.ends_with('\'')))
    {
        &trimmed[1..trimmed.len() - 1]
    } else {
        trimmed
    };
    if unquoted == "~" || unquoted.starts_with("~/") || unquoted.starts_with("~\\") {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"));
        if let Some(h) = home {
            let mut pb = PathBuf::from(h);
            let rest = unquoted[1..].trim_start_matches(['/', '\\']);
            if !rest.is_empty() {
                pb.push(rest);
            }
            return pb.to_string_lossy().into_owned();
        }
    }
    unquoted.to_string()
}

pub fn drop_target_label(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}
