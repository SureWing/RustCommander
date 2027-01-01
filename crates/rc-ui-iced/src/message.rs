//! Top-level iced message. Thin envelope around the UI-agnostic types in `state/`
//! plus view-only events that never reach the reducer.

use iced::{keyboard, system};
use rc_core::PaneId;

use crate::state::{BackendEvent, UiAction};

#[derive(Debug, Clone)]
pub enum Message {
    /// User intent -> `state::reducer::reduce`.
    Action(UiAction),
    /// Async result -> `state::reducer::apply`.
    Backend(BackendEvent),
    /// View-local bookkeeping (scroll offsets, raw input, renderer info) handled in `app.rs`.
    View(ViewEvent),
}

#[derive(Debug, Clone)]
pub enum ViewEvent {
    ListScrolled {
        pane: PaneId,
        offset_y: f32,
        viewport_height: f32,
    },
    Keyboard(keyboard::Event),
    SystemInfo(Box<system::Information>),
}

impl From<UiAction> for Message {
    fn from(a: UiAction) -> Self {
        Self::Action(a)
    }
}
