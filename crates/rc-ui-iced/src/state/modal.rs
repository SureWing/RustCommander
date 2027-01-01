//! Modal / overlay state machine (UI-agnostic).
//!
//! Exactly one modal is active at a time. Each variant owns whatever it needs to cancel
//! its background work when replaced (the v0.2.x code leaked workers when a new modal
//! overwrote an old one). Planned variants mirror the GPUI `ActiveModal`:
//! Conflict, Search, QuickJump, Settings, Rename, NewItem, AddressBar, TabAlias, Hotlist,
//! ContextMenu, RightDragMenu, ConfirmDelete, Properties, FolderSize, About ...

#[derive(Debug, Clone, Default, PartialEq)]
pub enum ModalState {
    #[default]
    None,
    /// Placeholder used by the skeleton to prove the overlay stack works.
    Message { title: String, body: String },
}

impl ModalState {
    pub fn is_open(&self) -> bool {
        !matches!(self, Self::None)
    }
}
