//! User intents. Toolkit-independent: produced by views, keymap and menus.
//!
//! Named `UiAction` to avoid colliding with `rc_core::keymap::Action`.
//! Add new variants here first, then handle them in `reducer::reduce`. Planned groups
//! (see roadmap) are listed as comments so the shape of the enum stays predictable.

use rc_core::keymap::Action as KeymapAction;
use rc_core::PaneId;

#[derive(Debug, Clone, PartialEq)]
pub enum UiAction {
    // ---- Pane focus & navigation -------------------------------------------------
    ActivatePane(PaneId),
    SwitchActivePane,
    MoveCursor(isize),
    CursorToStart,
    CursorToEnd,
    SetCursor {
        pane: PaneId,
        index: usize,
    },
    OpenCursor,
    OpenEntry {
        pane: PaneId,
        index: usize,
    },
    /// Total Commander `Backspace` / Directory Opus "double-click blank to go up".
    GoUp(PaneId),
    Refresh(PaneId),
    ToggleHidden,

    // ---- Selection (M2) ------------------------------------------------------------
    ToggleSelectAndAdvance,
    SelectAll,
    ClearSelection,

    // ---- Planned (see docs/iced-rewrite/ROADMAP.md) ---------------------------------
    // Tabs:      NewTab, CloseTab, SelectTab, LockTab, MoveTab, ReopenClosedTab ...
    // Transfer:  CopyToOpposite, MoveToOpposite, Delete, ResolveConflict ...
    // Modals:    OpenRename, OpenNewFolder, OpenQuickJump, OpenSearch, OpenSettings ...
    // Clipboard: CopyToClipboard, CutToClipboard, Paste ...
    // DnD:       DragStart, DragHover, Drop, ExternalDragOut ...
    CloseModal,
}

impl UiAction {
    /// Convert a configurable `rc_core::keymap::Action` into a `UiAction`.
    ///
    /// Returns `None` for keymap actions whose target feature is not wired yet (M2–M4).
    /// Takes `active` because actions like `NavigateUp` and `Refresh` target a pane.
    pub fn from_keymap_action(action: KeymapAction, active: PaneId) -> Option<Self> {
        match action {
            KeymapAction::SwitchPane => Some(Self::SwitchActivePane),
            KeymapAction::SelectToggle => Some(Self::ToggleSelectAndAdvance),
            KeymapAction::SelectAll => Some(Self::SelectAll),
            KeymapAction::NavigateUp => Some(Self::GoUp(active)),
            KeymapAction::ToggleHidden => Some(Self::ToggleHidden),
            KeymapAction::Refresh => Some(Self::Refresh(active)),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keymap_action_maps_supported_variants() {
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::SwitchPane, PaneId::Left),
            Some(UiAction::SwitchActivePane)
        );
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::NavigateUp, PaneId::Right),
            Some(UiAction::GoUp(PaneId::Right))
        );
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::Refresh, PaneId::Right),
            Some(UiAction::Refresh(PaneId::Right))
        );
        assert_eq!(
            UiAction::from_keymap_action(KeymapAction::CopyToOpposite, PaneId::Left),
            None
        );
    }
}
