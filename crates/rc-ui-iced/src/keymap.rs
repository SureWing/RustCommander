//! Keyboard -> `UiAction` mapping (Total Commander / v0.2.9 parity defaults).
//!
//! Two channels (see ARCHITECTURE.md §6.5):
//!   1. Global shortcuts: `keyboard::listen()` (only `Status::Ignored` events), so focused
//!      text inputs and IME composition are never hijacked.
//!   2. Modal keys: `event::listen_with` (both statuses), enabled only while a modal is open,
//!      because `text_input` captures Enter/Esc/Tab/Arrows in iced 0.14.

use iced::keyboard::{key::Named, Event, Key};
use rc_core::{KeymapConfig, PaneId};
use rc_platform::ClipboardOp;

use crate::state::{ModalKey, UiAction};

/// Global shortcut mapper (called only with `Status::Ignored` keyboard events).
pub fn map_key(
    event: &Event,
    active: PaneId,
    is_drives: bool,
    quick_filter_nonempty: bool,
    _keymap: &KeymapConfig,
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

    // AltGr arrives as Ctrl+Alt on Windows; never treat it as a Ctrl shortcut.
    let primary = modifiers.command() && !modifiers.alt();
    let alt_only = modifiers.alt() && !modifiers.command();
    let no_cmd_alt = !modifiers.command() && !modifiers.alt();
    let shift = modifiers.shift();

    // macOS Cmd+Q
    #[cfg(target_os = "macos")]
    if modifiers.logo() && !modifiers.alt() {
        if let Key::Character(c) = key.as_ref() {
            if c.eq_ignore_ascii_case("q") {
                return Some(UiAction::Quit);
            }
        }
    }

    match key.as_ref() {
        Key::Named(named) => {
            if primary {
                return match named {
                    Named::Tab => Some(UiAction::CycleTab {
                        delta: if shift { -1 } else { 1 },
                    }),
                    Named::ArrowLeft => Some(UiAction::OpenDirInLeftFromRightCursor),
                    Named::ArrowRight => Some(UiAction::OpenDirInRightFromLeftCursor),
                    Named::Backspace => Some(UiAction::RequestDelete { permanent: shift }),
                    _ => None,
                };
            }
            if alt_only {
                return match named {
                    Named::ArrowLeft => Some(UiAction::GoBack(active)),
                    Named::ArrowRight => Some(UiAction::GoForward(active)),
                    Named::Enter if shift => Some(UiAction::OpenFolderSize {
                        pane: active,
                        targets: None,
                    }),
                    Named::Enter => Some(UiAction::OpenSelectedWithSystem(active)),
                    _ => None,
                };
            }
            if no_cmd_alt {
                return match named {
                    Named::F1 => Some(UiAction::OpenAbout { tab: 1 }),
                    Named::F2 if !is_drives => Some(UiAction::OpenRenameModal(active)),
                    Named::F4 if shift && !is_drives => Some(UiAction::OpenNewItemModal {
                        pane: active,
                        is_dir: false,
                    }),
                    Named::F5 if !is_drives => Some(UiAction::CopyToOpposite),
                    Named::F6 if !is_drives => Some(UiAction::MoveToOpposite),
                    Named::F7 if !is_drives => Some(UiAction::OpenNewItemModal {
                        pane: active,
                        is_dir: true,
                    }),
                    Named::F8 | Named::Delete if !is_drives => {
                        Some(UiAction::RequestDelete { permanent: shift })
                    }
                    Named::Tab => Some(UiAction::SwitchActivePane),
                    Named::Enter => Some(UiAction::OpenCursor),
                    Named::Escape => {
                        if quick_filter_nonempty {
                            Some(UiAction::ClearQuickFilter(active))
                        } else {
                            Some(UiAction::ClearSelection)
                        }
                    }
                    Named::Backspace => Some(UiAction::PopQuickFilterChar),
                    Named::ArrowUp => Some(UiAction::MoveCursor { delta: -1, shift }),
                    Named::ArrowDown => Some(UiAction::MoveCursor { delta: 1, shift }),
                    Named::PageUp => Some(UiAction::MoveCursor { delta: -20, shift }),
                    Named::PageDown => Some(UiAction::MoveCursor { delta: 20, shift }),
                    Named::Home => Some(UiAction::CursorToStart { shift }),
                    Named::End => Some(UiAction::CursorToEnd { shift }),
                    Named::Space => {
                        if quick_filter_nonempty {
                            Some(UiAction::AppendQuickFilterChar(' '))
                        } else if !is_drives {
                            Some(UiAction::ToggleSelectAndAdvance)
                        } else {
                            None
                        }
                    }
                    Named::Insert if !is_drives => Some(UiAction::ToggleSelectAndAdvance),
                    _ => None,
                };
            }
            None
        }
        Key::Character(c) => {
            if primary {
                return match c.to_ascii_lowercase().as_str() {
                    "," => Some(UiAction::OpenSettings),
                    "f" if shift => Some(UiAction::OpenSearch),
                    "f" => Some(UiAction::OpenQuickJump),
                    "a" => Some(UiAction::SelectAll),
                    "c" => Some(UiAction::ClipboardCopyOrCut(ClipboardOp::Copy)),
                    "x" => Some(UiAction::ClipboardCopyOrCut(ClipboardOp::Cut)),
                    "v" => Some(UiAction::ClipboardPaste),
                    "d" => Some(UiAction::OpenHotlist),
                    "l" => Some(UiAction::OpenAddressBar(active)),
                    "r" if shift => Some(UiAction::ResetLockedTab(active)),
                    "r" => Some(UiAction::Refresh(active)),
                    "u" => Some(UiAction::SwapPanes),
                    "=" | "+" => Some(UiAction::SyncOppositeToActive),
                    "h" => Some(UiAction::ToggleHidden),
                    "t" if shift => Some(UiAction::ReopenClosedTab(active)),
                    "t" => Some(UiAction::NewTab(active)),
                    "s" if shift => Some(UiAction::CycleSplitLayout),
                    "w" => {
                        // Resolved with active tab index inside app.rs via a special lookup
                        // (or handled there). We return None here; handled in app.rs if needed.
                        None
                    }
                    _ => None,
                };
            }
            if no_cmd_alt {
                if c == "/" {
                    return Some(UiAction::FocusQuickFilter);
                }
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

/// Returns true when the key event is the close-tab shortcut (`Ctrl+W` / `Cmd+W`).
pub fn is_close_tab_shortcut(event: &Event) -> bool {
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return false;
    };
    let primary = modifiers.command() && !modifiers.alt();
    primary && matches!(key.as_ref(), Key::Character(c) if c.eq_ignore_ascii_case("w"))
}

/// Modal-scoped key mapper (receives BOTH `Ignored` and `Captured` events while a modal is open).
pub fn map_modal_key(event: &Event) -> Option<ModalKey> {
    let Event::KeyPressed { key, modifiers, .. } = event else {
        return None;
    };
    if modifiers.command() || modifiers.alt() {
        return None;
    }
    match key.as_ref() {
        Key::Named(Named::Escape) => Some(ModalKey::Escape),
        Key::Named(Named::Enter) => Some(ModalKey::Enter),
        Key::Named(Named::Tab) => Some(ModalKey::Tab),
        Key::Named(Named::ArrowUp) => Some(ModalKey::ArrowUp),
        Key::Named(Named::ArrowDown) => Some(ModalKey::ArrowDown),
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
            map_key(&ev, PaneId::Right, false, false, &km),
            Some(UiAction::PopQuickFilterChar)
        );
    }

    #[test]
    fn altgr_is_not_ctrl_shortcut() {
        let km = KeymapConfig::default();
        let ev = press(Key::Character("a".into()), Modifiers::CTRL | Modifiers::ALT);
        assert_eq!(map_key(&ev, PaneId::Left, false, false, &km), None);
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
