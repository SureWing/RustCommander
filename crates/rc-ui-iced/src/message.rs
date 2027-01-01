//! Top-level iced message. Thin envelope around the UI-agnostic types in `state/`
//! plus view-only events handled directly in `app.rs`.

use iced::{keyboard, mouse, system, window};
use rc_core::PaneId;

use crate::state::{BackendEvent, UiAction};

#[derive(Debug, Clone)]
pub enum Message {
    /// User intent -> `state::reducer::reduce`.
    Action(UiAction),
    /// Async result -> `state::reducer::apply`.
    Backend(BackendEvent),
    /// View-local bookkeeping (scroll offsets, raw input, window events, renderer info).
    View(ViewEvent),
}

#[derive(Debug, Clone)]
pub enum ViewEvent {
    ListScrolled {
        pane: PaneId,
        offset_x: f32,
        offset_y: f32,
        viewport_height: f32,
    },
    Keyboard(keyboard::Event),
    Mouse(mouse::Event),
    Window(window::Event),
    SystemInfo(Box<system::Information>),
    DriveTick,
    PollChannels,
    FlushFileDrops,
}

impl From<UiAction> for Message {
    fn from(a: UiAction) -> Self {
        Self::Action(a)
    }
}
