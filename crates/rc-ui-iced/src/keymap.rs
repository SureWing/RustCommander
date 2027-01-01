//! Keyboard -> `UiAction` mapping (Total Commander flavoured defaults).
//!
//! Only events that no widget captured reach this function (see
//! `subscriptions::all`), so focused text inputs / IME composition are never hijacked —
//! a v0.2.x QuickJump bug class that the iced event model avoids by construction.
//!
//! TODO(M4): load bindings from `rc_core::KeymapConfig` instead of this hard-coded table.

use iced::keyboard::{key::Named, Event, Key};
use rc_core::PaneId;

use crate::state::UiAction;

pub fn map_key(event: &Event, modal_open: bool, active: PaneId) -> Option<UiAction> {
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if modal_open {
        return matches!(key, Key::Named(Named::Escape)).then_some(UiAction::CloseModal);
    }
    // AltGr arrives as Ctrl+Alt on Windows; never treat it as a Ctrl shortcut.
    let plain_cmd = modifiers.command() && !modifiers.alt();
    let no_mods = !modifiers.command() && !modifiers.alt();

    match key.as_ref() {
        Key::Named(named) if no_mods => Some(match named {
            Named::ArrowUp => UiAction::MoveCursor(-1),
            Named::ArrowDown => UiAction::MoveCursor(1),
            Named::PageUp => UiAction::MoveCursor(-20),
            Named::PageDown => UiAction::MoveCursor(20),
            Named::Home => UiAction::CursorToStart,
            Named::End => UiAction::CursorToEnd,
            Named::Enter => UiAction::OpenCursor,
            Named::Tab => UiAction::SwitchActivePane,
            Named::Space | Named::Insert => UiAction::ToggleSelectAndAdvance,
            Named::Escape => UiAction::ClearSelection,
            Named::Backspace => UiAction::GoUp(active),
            // Reserved (M3): F2 rename, F5 copy, F6 move, F7 mkdir, F8/Delete delete.
            _ => return None,
        }),
        Key::Character(c) if plain_cmd => match c.to_ascii_lowercase().as_str() {
            "a" => Some(UiAction::SelectAll),
            "h" => Some(UiAction::ToggleHidden),
            "r" => Some(UiAction::Refresh(active)),
            _ => None,
        },
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::{key::Physical, Location, Modifiers};

    fn press(key: Key, modifiers: Modifiers) -> Event {
        Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers,
            text: None,
            repeat: false,
        }
    }

    #[test]
    fn backspace_goes_up_in_active_pane() {
        let ev = press(Key::Named(Named::Backspace), Modifiers::empty());
        assert_eq!(
            map_key(&ev, false, PaneId::Right),
            Some(UiAction::GoUp(PaneId::Right))
        );
    }

    #[test]
    fn altgr_is_not_ctrl_shortcut() {
        let ev = press(Key::Character("a".into()), Modifiers::CTRL | Modifiers::ALT);
        assert_eq!(map_key(&ev, false, PaneId::Left), None);
    }

    #[test]
    fn modal_only_accepts_escape() {
        let ev = press(Key::Named(Named::Enter), Modifiers::empty());
        assert_eq!(map_key(&ev, true, PaneId::Left), None);
    }
}
