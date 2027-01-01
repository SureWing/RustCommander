//! UI-agnostic application state ("presenter" layer).
//!
//! HARD RULE: nothing in `state/` may import `iced`. This keeps every business rule
//! unit-testable and lets us swap the UI toolkit again without rewriting logic.
//!
//! Flow: `UiAction` (user intent) / `BackendEvent` (async result)
//!        -> `reducer::{reduce, apply}` mutates `AppState`
//!        -> returns `Vec<Effect>` that `app.rs` turns into iced `Task`s.

pub mod action;
pub mod effect;
pub mod event;
pub mod generation;
pub mod modal;
pub mod reducer;

use std::path::PathBuf;

use rc_core::{
    AppConfig, DualPaneModel, PaneId, PaneState, PaneTabManager, PersistedTabs, PortablePaths,
    SortSpec,
};
use rc_vfs::VfsPath;

pub use action::UiAction;
pub use effect::{Effect, UiEffect};
pub use event::BackendEvent;
pub use generation::PaneGenerations;
pub use modal::ModalState;

/// Everything needed to construct the initial [`AppState`]. Produced by `rc-app-iced`.
#[derive(Debug, Clone)]
pub struct StateInit {
    pub config: AppConfig,
    pub paths: PortablePaths,
    pub tabs: PersistedTabs,
    pub initial_left: Option<PathBuf>,
    pub initial_right: Option<PathBuf>,
    /// `false` when another instance owns the config (e.g. `--new-window`).
    pub persist_enabled: bool,
}

/// Root application state. Owned by `app::App`, mutated only by `reducer`.
#[derive(Debug)]
pub struct AppState {
    pub config: AppConfig,
    pub paths: PortablePaths,
    pub model: DualPaneModel,
    pub generations: PaneGenerations,
    pub modal: ModalState,
    pub status: Option<String>,
    pub persist_enabled: bool,
}

impl AppState {
    pub fn new(init: StateInit) -> Self {
        let fallback = VfsPath::Local(default_start_dir());
        let StateInit {
            config,
            paths,
            tabs,
            initial_left,
            initial_right,
            persist_enabled,
        } = init;

        let make_pane = |persisted, active, initial: Option<PathBuf>| {
            let mut mgr = PaneTabManager::from_persisted(persisted, active, fallback.clone());
            if let Some(p) = initial {
                mgr.navigate(VfsPath::Local(p));
            }
            PaneState::new(mgr, SortSpec::default(), config.show_hidden)
        };
        let left = make_pane(tabs.left, tabs.left_active, initial_left);
        let right = make_pane(tabs.right, tabs.right_active, initial_right);
        let model = DualPaneModel::new(left, right, config.split_layout);

        Self {
            config,
            paths,
            model,
            generations: PaneGenerations::default(),
            modal: ModalState::None,
            status: None,
            persist_enabled,
        }
    }

    pub fn pane(&self, id: PaneId) -> &PaneState {
        self.model.pane(id)
    }

    pub fn pane_mut(&mut self, id: PaneId) -> &mut PaneState {
        self.model.pane_mut(id)
    }
}

fn default_start_dir() -> PathBuf {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("/"))
}
