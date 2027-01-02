//! Keyboard -> `UiAction` mapping (Total Commander / v0.2.9 parity + `KeymapConfig` support).
//!
//! Two channels (see ARCHITECTURE.md §6.5):
//!   1. Global shortcuts: `keyboard::listen()` (only `Status::Ignored` events), so focused
//!      text inputs and IME composition are never hijacked.
//!   2. Modal keys: `event::listen_with` (both statuses), enabled only while a modal is open,
//!      specifically omitting `Enter` on text-input modals so IME confirmation & `on_submit`
//!      never double-fire.

use iced::keyboard::{key::Named, Event, Key, Modifiers};
use rc_core::keymap::{Action as KeymapAction, KeyStroke};
use rc_core::{KeymapConfig, PaneId};
use rc_platform::ClipboardOp;

use crate::state::{ModalKey, UiAction};

/// AltGr detection.
///
/// * Windows / Linux: AltGr is reported as **Ctrl+Alt**.
/// * macOS: AltGr is **Ctrl+Option**, while `Modifiers::command()` is the **Cmd** key.
///
/// `Modifiers::control()` is the physical Ctrl bit on every platform, so
/// `control() && alt()` identifies AltGr correctly everywhere. Using
/// `command() && alt()` instead would classify the very common macOS
/// **Cmd+Option** chord as AltGr and silently drop it.
#[inline]
fn is_altgr(modifiers: Modifiers) -> bool {
    modifiers.control() && modifiers.alt()
}

fn event_matches_stroke(event: &Event, stroke: &KeyStroke) -> bool {
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return false;
    };
    let ctrl_or_cmd = modifiers.command();
    let alt = modifiers.alt();
    let shift = modifiers.shift();
    // Never treat AltGr as a Ctrl shortcut.
    if is_altgr(*modifiers) {
        return false;
    }
    if ctrl_or_cmd != stroke.ctrl || alt != stroke.alt || shift != stroke.shift {
        return false;
    }
    let want = stroke.key.to_ascii_lowercase();
    match key.as_ref() {
        Key::Named(named) => match want.as_str() {
            "tab" => matches!(named, Named::Tab),
            "enter" | "return" => matches!(named, Named::Enter),
            "escape" | "esc" => matches!(named, Named::Escape),
            "backspace" => matches!(named, Named::Backspace),
            "delete" | "del" => matches!(named, Named::Delete),
            "space" => matches!(named, Named::Space),
            "insert" | "ins" => matches!(named, Named::Insert),
            "left" | "arrowleft" => matches!(named, Named::ArrowLeft),
            "right" | "arrowright" => matches!(named, Named::ArrowRight),
            "up" | "arrowup" => matches!(named, Named::ArrowUp),
            "down" | "arrowdown" => matches!(named, Named::ArrowDown),
            "home" => matches!(named, Named::Home),
            "end" => matches!(named, Named::End),
            "pageup" => matches!(named, Named::PageUp),
            "pagedown" => matches!(named, Named::PageDown),
            "f1" => matches!(named, Named::F1),
            "f2" => matches!(named, Named::F2),
            "f3" => matches!(named, Named::F3),
            "f4" => matches!(named, Named::F4),
            "f5" => matches!(named, Named::F5),
            "f6" => matches!(named, Named::F6),
            "f7" => matches!(named, Named::F7),
            "f8" => matches!(named, Named::F8),
            "f9" => matches!(named, Named::F9),
            "f10" => matches!(named, Named::F10),
            "f11" => matches!(named, Named::F11),
            "f12" => matches!(named, Named::F12),
            _ => false,
        },
        Key::Character(c) => c.to_ascii_lowercase() == want,
        _ => false,
    }
}

/// Returns true when the key event matches the configured `CloseTab` binding.
pub fn is_close_tab_shortcut(event: &Event, keymap: &KeymapConfig) -> bool {
    if let Some(stroke) = keymap.bindings.get(&KeymapAction::CloseTab) {
        return event_matches_stroke(event, stroke);
    }
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return false;
    };
    let primary = modifiers.command() && !modifiers.alt();
    primary && matches!(key.as_ref(), Key::Character(c) if c.eq_ignore_ascii_case("w"))
}

/// Global shortcut mapper (called only with `Status::Ignored` keyboard events).
pub fn map_key(
    event: &Event,
    active: PaneId,
    is_drives: bool,
    quick_filter_nonempty: bool,
    keymap: &KeymapConfig,
) -> Option<UiAction> {
    let Event::KeyPressed {
        key,
        modifiers,
        text,
        ..
    } = event
    else {
        return None;
    };

    // AltGr arrives as Ctrl+Alt (Windows/Linux) or Ctrl+Option (macOS); never treat it as a
    // Ctrl/Alt shortcut, but still allow printable AltGr characters
    // (`@`, `€`, `\`, `{`, `[`, etc.) in quick filter.
    let altgr = is_altgr(*modifiers);
    let primary = modifiers.command() && !modifiers.alt();
    let alt_only = modifiers.alt() && !modifiers.command();
    let no_cmd_alt = !modifiers.command() && !modifiers.alt();
    // Physical Ctrl without Cmd/Alt — on macOS this is the only way to reach Ctrl+Tab,
    // since `command()` is the Cmd key there.
    let ctrl_only = modifiers.control() && !modifiers.command() && !modifiers.alt();
    let shift = modifiers.shift();

    // 1. Check user-configurable bindings from `keymap.toml` first (skipping CloseTab,
    //    which needs the active tab index and is checked by `is_close_tab_shortcut`).
    if !altgr {
        for (&km_action, stroke) in &keymap.bindings {
            if km_action == KeymapAction::CloseTab {
                continue;
            }
            if !event_matches_stroke(event, stroke) {
                continue;
            }
            // Context guards: avoid destructive/file actions on Drives view;
            // keep Space/Backspace usable inside an active quick filter.
            match km_action {
                KeymapAction::NavigateUp if no_cmd_alt && quick_filter_nonempty => {
                    return Some(UiAction::PopQuickFilterChar);
                }
                KeymapAction::SelectToggle if no_cmd_alt && quick_filter_nonempty => {
                    return Some(UiAction::AppendQuickFilterChar(' '));
                }
                KeymapAction::CopyToOpposite
                | KeymapAction::MoveToOpposite
                | KeymapAction::NewFolder
                | KeymapAction::NewFile
                | KeymapAction::Rename
                | KeymapAction::DeleteTrash
                | KeymapAction::DeletePermanent
                | KeymapAction::SelectToggle
                | KeymapAction::SelectAll
                | KeymapAction::CopyClipboard
                | KeymapAction::CutClipboard
                    if is_drives =>
                {
                    return None;
                }
                KeymapAction::ClearQuickFilter if !quick_filter_nonempty => {
                    return Some(UiAction::ClearSelection);
                }
                _ => return UiAction::from_keymap_action(km_action, active),
            }
        }
    }

    // macOS Cmd+Q
    #[cfg(target_os = "macos")]
    if modifiers.logo() && !modifiers.alt() {
        if let Key::Character(c) = key.as_ref() {
            if c.eq_ignore_ascii_case("q") {
                return Some(UiAction::Quit);
            }
        }
    }

    // 2. Non-configurable / navigation defaults.
    match key.as_ref() {
        Key::Named(named) => {
            if ctrl_only {
                return match named {
                    Named::Tab => Some(UiAction::CycleTab {
                        delta: if shift { -1 } else { 1 },
                    }),
                    _ => None,
                };
            }
            if primary {
                return match named {
                    Named::Tab => Some(UiAction::CycleTab {
                        delta: if shift { -1 } else { 1 },
                    }),
                    Named::ArrowLeft => Some(UiAction::OpenDirInLeftFromRightCursor),
                    Named::ArrowRight => Some(UiAction::OpenDirInRightFromLeftCursor),
                    Named::Backspace if !is_drives => {
                        Some(UiAction::RequestDelete { permanent: shift })
                    }
                    _ => None,
                };
            }
            if alt_only {
                return match named {
                    Named::Enter if shift && !is_drives => Some(UiAction::OpenFolderSize {
                        pane: active,
                        targets: None,
                    }),
                    Named::Enter if !is_drives => {
                        // Match TC / Explorer: Alt+Enter opens Properties (via cursor entry in reducer).
                        Some(UiAction::OpenPropertiesForCursor(active))
                    }
                    _ => None,
                };
            }
            if no_cmd_alt {
                return match named {
                    Named::F1 => Some(UiAction::OpenAbout { tab: 1 }),
                    Named::F8 if !is_drives => Some(UiAction::RequestDelete { permanent: shift }),
                    Named::Enter if shift => Some(UiAction::OpenSelectedWithSystem(active)),
                    Named::Enter => Some(UiAction::OpenCursor),
                    Named::ArrowUp => Some(UiAction::MoveCursor { delta: -1, shift }),
                    Named::ArrowDown => Some(UiAction::MoveCursor { delta: 1, shift }),
                    Named::PageUp => Some(UiAction::MoveCursor { delta: -20, shift }),
                    Named::PageDown => Some(UiAction::MoveCursor { delta: 20, shift }),
                    Named::Home => Some(UiAction::CursorToStart { shift }),
                    Named::End => Some(UiAction::CursorToEnd { shift }),
                    Named::Insert if !is_drives => Some(UiAction::ToggleSelectAndAdvance),
                    _ => None,
                };
            }
            None
        }
        Key::Character(c) => {
            if primary {
                return match c.to_ascii_lowercase().as_str() {
                    "," if !shift => Some(UiAction::OpenSettings),
                    "f" if !shift => Some(UiAction::OpenQuickJump),
                    "l" if !shift => Some(UiAction::OpenAddressBar(active)),
                    "u" if !shift => Some(UiAction::SwapPanes),
                    "=" if !shift => Some(UiAction::SyncOppositeToActive),
                    "+" => Some(UiAction::SyncOppositeToActive),
                    "c" if !shift && !is_drives => {
                        Some(UiAction::ClipboardCopyOrCut(ClipboardOp::Copy))
                    }
                    "x" if !shift && !is_drives => {
                        Some(UiAction::ClipboardCopyOrCut(ClipboardOp::Cut))
                    }
                    "v" if !shift && !is_drives => Some(UiAction::ClipboardPaste),
                    _ => None,
                };
            }
            if no_cmd_alt || altgr {
                if let Some(txt) = text.as_deref() {
                    let mut chars = txt.chars();
                    if let (Some(ch), None) = (chars.next(), chars.next()) {
                        if !ch.is_control() {
                            return Some(UiAction::AppendQuickFilterChar(ch));
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Modal-scoped key mapper (receives BOTH `Ignored` and `Captured` events while a modal is open).
pub fn map_modal_key(event: &Event) -> Option<ModalKey> {
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if modifiers.command() || modifiers.control() || modifiers.alt() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::Escape) => Some(ModalKey::Escape),
        Key::Named(Named::Enter) => Some(ModalKey::Enter),
        Key::Named(Named::Tab) => Some(ModalKey::Tab),
        Key::Named(Named::ArrowUp) => Some(ModalKey::ArrowUp),
        Key::Named(Named::ArrowDown) => Some(ModalKey::ArrowDown),
        Key::Named(Named::ArrowLeft) => Some(ModalKey::ArrowLeft),
        Key::Named(Named::ArrowRight) => Some(ModalKey::ArrowRight),
        Key::Named(Named::F2) => Some(ModalKey::F2),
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
    fn backspace_pops_filter_or_goes_up() {
        let km = KeymapConfig::default();
        let ev = press(Key::Named(Named::Backspace), Modifiers::empty());
        assert_eq!(
            map_key(&ev, PaneId::Right, false, true, &km),
            Some(UiAction::PopQuickFilterChar)
        );
        assert_eq!(
            map_key(&ev, PaneId::Right, false, false, &km),
            Some(UiAction::GoUp(PaneId::Right))
        );
    }

    #[test]
    fn altgr_is_not_ctrl_shortcut() {
        let km = KeymapConfig::default();
        let ev = press(Key::Character("a".into()), Modifiers::CTRL | Modifiers::ALT);
        assert_eq!(map_key(&ev, PaneId::Left, false, false, &km), None);
    }

    #[test]
    fn altgr_printable_text_types_into_quick_filter() {
        let km = KeymapConfig::default();
        let ev = Event::KeyPressed {
            modified_key: Key::Character("@".into()),
            key: Key::Character("@".into()),
            physical_key: Physical::Unidentified(iced::keyboard::key::NativeCode::Unidentified),
            location: Location::Standard,
            modifiers: Modifiers::CTRL | Modifiers::ALT,
            text: Some("@".into()),
            repeat: false,
        };
        assert_eq!(
            map_key(&ev, PaneId::Left, false, false, &km),
            Some(UiAction::AppendQuickFilterChar('@'))
        );
    }

    #[test]
    fn custom_keymap_binding_is_respected() {
        let mut km = KeymapConfig::default();
        km.bindings.insert(
            KeymapAction::Refresh,
            KeyStroke::new("f9", false, false, false),
        );
        let ev = press(Key::Named(Named::F9), Modifiers::empty());
        assert_eq!(
            map_key(&ev, PaneId::Right, false, false, &km),
            Some(UiAction::Refresh(PaneId::Right))
        );
    }

    #[test]
    fn tc_function_keys_map_correctly() {
        let km = KeymapConfig::default();
        assert_eq!(
            map_key(
                &press(Key::Named(Named::F5), Modifiers::empty()),
                PaneId::Left,
                false,
                false,
                &km
            ),
            Some(UiAction::CopyToOpposite)
        );
        assert_eq!(
            map_key(
                &press(Key::Named(Named::F6), Modifiers::empty()),
                PaneId::Left,
                false,
                false,
                &km
            ),
            Some(UiAction::MoveToOpposite)
        );
        assert_eq!(
            map_key(
                &press(Key::Named(Named::F7), Modifiers::empty()),
                PaneId::Left,
                false,
                false,
                &km
            ),
            Some(UiAction::OpenNewItemModal {
                pane: PaneId::Left,
                is_dir: true
            })
        );
    }

    #[test]
    fn modal_key_maps_esc_enter_tab_arrows_f2() {
        assert_eq!(
            map_modal_key(&press(Key::Named(Named::Escape), Modifiers::empty())),
            Some(ModalKey::Escape)
        );
        assert_eq!(
            map_modal_key(&press(Key::Named(Named::Enter), Modifiers::empty())),
            Some(ModalKey::Enter)
        );
        assert_eq!(
            map_modal_key(&press(Key::Named(Named::F2), Modifiers::empty())),
            Some(ModalKey::F2)
        );
        assert_eq!(
            map_modal_key(&press(Key::Named(Named::Enter), Modifiers::CTRL)),
            None
        );
    }
}
