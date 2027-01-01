use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    SwitchPane,
    CopyToOpposite,
    MoveToOpposite,
    NewFolder,
    NewFile,
    Rename,
    DeleteTrash,
    DeletePermanent,
    SelectToggle,
    SelectAll,
    NavigateUp,
    NavigateBack,
    NavigateForward,
    NewTab,
    CloseTab,
    ReopenClosedTab,
    ResetLockedTab,
    ToggleHidden,
    FocusQuickFilter,
    ClearQuickFilter,
    OpenSearch,
    OpenHotlist,
    CopyClipboard,
    CutClipboard,
    PasteClipboard,
    Refresh,
    CycleSplitLayout,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyStroke {
    pub key: String,
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub shift: bool,
    #[serde(default)]
    pub alt: bool,
}

impl KeyStroke {
    pub fn new(key: impl Into<String>, ctrl: bool, shift: bool, alt: bool) -> Self {
        Self {
            key: key.into(),
            ctrl,
            shift,
            alt,
        }
    }

    pub fn format_display(&self) -> String {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        parts.push(&self.key);
        parts.join("+")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct KeymapConfig {
    pub bindings: BTreeMap<Action, KeyStroke>,
}

impl Default for KeymapConfig {
    fn default() -> Self {
        let mut b = BTreeMap::new();
        b.insert(
            Action::SwitchPane,
            KeyStroke::new("tab", false, false, false),
        );
        b.insert(
            Action::CopyToOpposite,
            KeyStroke::new("f5", false, false, false),
        );
        b.insert(
            Action::MoveToOpposite,
            KeyStroke::new("f6", false, false, false),
        );
        b.insert(Action::NewFolder, KeyStroke::new("f7", false, false, false));
        b.insert(Action::NewFile, KeyStroke::new("f4", false, true, false));
        b.insert(Action::Rename, KeyStroke::new("f2", false, false, false));
        b.insert(
            Action::DeleteTrash,
            KeyStroke::new("delete", false, false, false),
        );
        b.insert(
            Action::DeletePermanent,
            KeyStroke::new("delete", false, true, false),
        );
        b.insert(
            Action::SelectToggle,
            KeyStroke::new("space", false, false, false),
        );
        b.insert(Action::SelectAll, KeyStroke::new("a", true, false, false));
        b.insert(
            Action::NavigateUp,
            KeyStroke::new("backspace", false, false, false),
        );
        b.insert(
            Action::NavigateBack,
            KeyStroke::new("left", false, false, true),
        );
        b.insert(
            Action::NavigateForward,
            KeyStroke::new("right", false, false, true),
        );
        b.insert(Action::NewTab, KeyStroke::new("t", true, false, false));
        b.insert(Action::CloseTab, KeyStroke::new("w", true, false, false));
        b.insert(
            Action::ReopenClosedTab,
            KeyStroke::new("t", true, true, false),
        );
        b.insert(
            Action::ResetLockedTab,
            KeyStroke::new("r", true, true, false),
        );
        b.insert(
            Action::ToggleHidden,
            KeyStroke::new("h", true, false, false),
        );
        b.insert(
            Action::FocusQuickFilter,
            KeyStroke::new("/", false, false, false),
        );
        b.insert(
            Action::ClearQuickFilter,
            KeyStroke::new("escape", false, false, false),
        );
        b.insert(Action::OpenSearch, KeyStroke::new("f", true, true, false));
        b.insert(Action::OpenHotlist, KeyStroke::new("d", true, false, false));
        b.insert(
            Action::CopyClipboard,
            KeyStroke::new("c", true, false, false),
        );
        b.insert(
            Action::CutClipboard,
            KeyStroke::new("x", true, false, false),
        );
        b.insert(
            Action::PasteClipboard,
            KeyStroke::new("v", true, false, false),
        );
        b.insert(Action::Refresh, KeyStroke::new("r", true, false, false));
        b.insert(
            Action::CycleSplitLayout,
            KeyStroke::new("s", true, true, false),
        );
        Self { bindings: b }
    }
}
