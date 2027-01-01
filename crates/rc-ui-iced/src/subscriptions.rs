//! Long-lived event sources.
//!
//! Planned (see ROADMAP): directory watcher (`rc_core::DirectoryWatcher`), transfer
//! progress stream, single-instance IPC (`rc_platform::SingleInstanceGuard`), window
//! events (geometry persistence), periodic drive refresh.

use iced::{keyboard, Subscription};

use crate::app::App;
use crate::message::{Message, ViewEvent};

pub fn all(_app: &App) -> Subscription<Message> {
    Subscription::batch([
        // `keyboard::listen` only yields events no widget captured (status = Ignored).
        keyboard::listen().map(|event| Message::View(ViewEvent::Keyboard(event))),
    ])
}
