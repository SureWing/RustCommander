//! Long-lived event sources: global keyboard, modal keyboard, window lifecycle,
//! periodic drive refresh.

use std::time::Duration;

use iced::{event, keyboard, mouse, time, window, Event, Subscription};

use crate::app::App;
use crate::keymap;
use crate::message::{Message, ViewEvent};
use crate::state::UiAction;

pub fn all(app: &App) -> Subscription<Message> {
    let gesture_active = !app.state.gesture.is_idle();
    let mut subs = vec![
        // Global shortcuts: only Status::Ignored events reach this stream.
        keyboard::listen().map(|event| Message::View(ViewEvent::Keyboard(event))),
        // Track cursor position for accurate context menus, drag initiation, and marquee.
        event::listen_with(|event, _status, _window| match event {
            Event::Mouse(m @ mouse::Event::CursorMoved { .. }) => {
                Some(Message::View(ViewEvent::Mouse(m)))
            }
            _ => None,
        }),
        // Window lifecycle: geometry persistence, external file drop, focus loss recovery, close.
        window::events().map(|(_id, event)| Message::View(ViewEvent::Window(event))),
        // Refresh drive list every 30s so USB/network mounts appear automatically.
        time::every(Duration::from_secs(30)).map(|_| Message::View(ViewEvent::DriveTick)),
    ];

    if gesture_active {
        subs.push(event::listen_with(|event, _status, _window| match event {
            Event::Mouse(m @ mouse::Event::ButtonReleased(_)) => {
                Some(Message::View(ViewEvent::Mouse(m)))
            }
            _ => None,
        }));
    }

    if app.state.modal.is_open() {
        // Dual-status channel so Esc/Enter/Tab/Arrows/F2 work even when a text_input has focus.
        subs.push(event::listen_with(|event, _status, _window| {
            let Event::Keyboard(k_ev) = event else {
                return None;
            };
            keymap::map_modal_key(&k_ev).map(|mk| Message::Action(UiAction::ModalKey(mk)))
        }));
    }

    // Long-lived watcher / single-instance IPC channels are polled via a lightweight tick
    // only while a receiver is installed (zero extra thread overhead, clean lifecycle).
    if app.has_background_receivers() {
        subs.push(
            time::every(Duration::from_millis(80)).map(|_| Message::View(ViewEvent::PollChannels)),
        );
    }

    Subscription::batch(subs)
}
