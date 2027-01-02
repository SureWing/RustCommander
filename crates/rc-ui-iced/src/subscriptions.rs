//! Long-lived event sources: global keyboard, modal keyboard, live modifier & pointer
//! tracking, window lifecycle, periodic drive refresh, and external-drop flush tick.

use std::time::Duration;

use iced::{event, keyboard, mouse, time, window, Event, Subscription};

use crate::app::App;
use crate::keymap;
use crate::message::{Message, ViewEvent};
use crate::state::UiAction;

pub fn all(app: &App) -> Subscription<Message> {
    let gesture_active = !app.state.gesture.is_idle();
    let has_pending_drop = app.has_pending_file_drops();

    let mut subs = vec![
        // Global shortcuts: only Status::Ignored events reach this stream.
        keyboard::listen().map(|event| Message::View(ViewEvent::Keyboard(event))),
        // Always track modifier changes and cursor position (dual-status so input focus
        // never causes `current_modifiers` to drift).
        event::listen_with(|event, _status, _window| match event {
            Event::Keyboard(k @ keyboard::Event::ModifiersChanged(_)) => {
                Some(Message::View(ViewEvent::Keyboard(k)))
            }
            Event::Mouse(m @ mouse::Event::CursorMoved { .. }) => {
                Some(Message::View(ViewEvent::Mouse(m)))
            }
            Event::Mouse(m @ mouse::Event::CursorLeft) => Some(Message::View(ViewEvent::Mouse(m))),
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
        // Only intercept modal keys when no `text_input` is already consuming them via
        // IME or `on_submit`.
        //
        // `text_input` captures Enter / Backspace / Delete / Home / End / ArrowLeft /
        // ArrowRight / Escape. When such an event arrives with `Status::Captured` the
        // widget already handled it, so the modal must not act on it a second time
        // (e.g. `Enter` would submit twice, `ArrowLeft`/`ArrowRight` would move the
        // caret *and* the modal selection at the same time).
        //
        // `ArrowUp` / `ArrowDown` are never captured by `text_input`, so they always
        // reach the modal — that is how the result list and the QuickJump action menu
        // are navigated while the query input keeps the focus.
        subs.push(event::listen_with(|event, status, _window| {
            let Event::Keyboard(k_ev) = event else {
                return None;
            };
            let mk = keymap::map_modal_key(&k_ev)?;
            if status == event::Status::Captured
                && matches!(
                    mk,
                    crate::state::ModalKey::Enter
                        | crate::state::ModalKey::ArrowLeft
                        | crate::state::ModalKey::ArrowRight
                )
            {
                return None;
            }
            Some(Message::Action(UiAction::ModalKey(mk)))
        }));
    }

    // Batch rapid `window::Event::FileDropped` events into a single transfer job.
    if has_pending_drop {
        subs.push(
            time::every(Duration::from_millis(60))
                .map(|_| Message::View(ViewEvent::FlushFileDrops)),
        );
    }

    if app.has_background_receivers() {
        subs.push(
            time::every(Duration::from_millis(80)).map(|_| Message::View(ViewEvent::PollChannels)),
        );
    }

    Subscription::batch(subs)
}
