//! Pure pointer gesture state machine (UI-agnostic).
//!
//! Tracks click, internal drag-and-drop, right-button drag, marquee selection,
//! tab drag-reorder / cross-pane transfer, split resize, and column resize/reorder.
//! Never depends on OS cursor grab; recovers cleanly on any new press or window unfocus.

use std::collections::HashSet;
use std::path::PathBuf;

use rc_core::{ColumnKind, DragButton, DragModifiers, DropIntent, PaneId};

pub const DRAG_THRESHOLD_PX: f32 = 5.0;
pub const RIGHT_DRAG_THRESHOLD_PX: f32 = 6.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Point2 {
    pub x: f32,
    pub y: f32,
}

impl Point2 {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }

    pub fn distance(self, other: Self) -> f32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        (dx * dx + dy * dy).sqrt()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropTarget {
    PaneBlank {
        pane: PaneId,
        target_dir: PathBuf,
    },
    Subfolder {
        pane: PaneId,
        target_dir: PathBuf,
    },
    Tab {
        pane: PaneId,
        tab_index: usize,
        target_dir: PathBuf,
    },
    Breadcrumb {
        pane: PaneId,
        segment_index: usize,
        target_dir: PathBuf,
    },
}

impl DropTarget {
    pub fn pane(&self) -> PaneId {
        match self {
            Self::PaneBlank { pane, .. }
            | Self::Subfolder { pane, .. }
            | Self::Tab { pane, .. }
            | Self::Breadcrumb { pane, .. } => *pane,
        }
    }

    pub fn dir(&self) -> &PathBuf {
        match self {
            Self::PaneBlank { target_dir, .. }
            | Self::Subfolder { target_dir, .. }
            | Self::Tab { target_dir, .. }
            | Self::Breadcrumb { target_dir, .. } => target_dir,
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq)]
pub enum GestureState {
    #[default]
    Idle,
    PressingRow {
        pane: PaneId,
        index: usize,
        sources: Vec<PathBuf>,
        origin: Point2,
        button: DragButton,
        modifiers: DragModifiers,
    },
    PressingBlank {
        pane: PaneId,
        origin: Point2,
        origin_content_y: f32,
        modifiers: DragModifiers,
        base_selection: HashSet<PathBuf>,
    },
    Dragging {
        source_pane: PaneId,
        sources: Vec<PathBuf>,
        button: DragButton,
        origin: Point2,
        current: Point2,
        hover: Option<DropTarget>,
        intent: DropIntent,
    },
    Marquee {
        pane: PaneId,
        origin: Point2,
        origin_content_y: f32,
        current: Point2,
        current_content_y: f32,
        additive: bool,
        toggle: bool,
        base_selection: HashSet<PathBuf>,
    },
    DraggingTab {
        source_pane: PaneId,
        source_index: usize,
        label: String,
        origin: Point2,
        current: Point2,
        active: bool,
        hover_tab: Option<(PaneId, usize)>,
    },
    ResizingSplit {
        origin_x: f32,
        origin_y: f32,
        initial_ratio: f32,
    },
    ResizingColumn {
        pane: PaneId,
        col: ColumnKind,
        origin_x: f32,
        initial_width: f32,
    },
    DraggingColumn {
        pane: PaneId,
        col: ColumnKind,
        origin_x: f32,
        current_x: f32,
        active: bool,
        target_slot: Option<usize>,
    },
}

impl GestureState {
    pub fn is_capturing(&self) -> bool {
        match self {
            Self::Dragging { .. }
            | Self::Marquee { .. }
            | Self::ResizingSplit { .. }
            | Self::ResizingColumn { .. } => true,
            Self::DraggingTab { active, .. } | Self::DraggingColumn { active, .. } => *active,
            Self::Idle | Self::PressingRow { .. } | Self::PressingBlank { .. } => false,
        }
    }

    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn active_drag_visual(&self) -> Option<(Point2, usize, &DropIntent, Option<&DropTarget>)> {
        match self {
            Self::Dragging {
                sources,
                current,
                intent,
                hover,
                ..
            } => Some((*current, sources.len(), intent, hover.as_ref())),
            _ => None,
        }
    }

    pub fn reset(&mut self) {
        *self = Self::Idle;
    }
}

/// Pure drag-over target validation: cannot drop onto self, descendant, or current parent.
/// Normalizes Windows extended-length prefixes (`\\?\`) and folds case on Windows.
pub fn is_valid_paths_drop(paths: &[PathBuf], dst: &std::path::Path) -> bool {
    let norm = |p: &std::path::Path| -> PathBuf {
        let stripped = rc_vfs::strip_extended_path_prefix(&p.to_string_lossy());
        #[cfg(windows)]
        {
            PathBuf::from(stripped.replace('/', "\\").to_lowercase())
        }
        #[cfg(not(windows))]
        {
            PathBuf::from(stripped)
        }
    };
    let dst_n = norm(dst);
    !paths.is_empty()
        && !paths.iter().any(|src| {
            let src_n = norm(src);
            dst_n == src_n || dst_n.starts_with(&src_n) || src_n.parent() == Some(dst_n.as_path())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gesture_capturing_semantics() {
        let idle = GestureState::Idle;
        assert!(!idle.is_capturing());
        let drag = GestureState::Dragging {
            source_pane: PaneId::Left,
            sources: vec![PathBuf::from("/a")],
            button: DragButton::Left,
            origin: Point2::new(0.0, 0.0),
            current: Point2::new(20.0, 20.0),
            hover: None,
            intent: DropIntent::Ignored,
        };
        assert!(drag.is_capturing());
    }

    #[test]
    fn valid_drop_rejects_self_descendant_and_parent() {
        let src = vec![PathBuf::from("/a/b")];
        assert!(!is_valid_paths_drop(&src, std::path::Path::new("/a/b")));
        assert!(!is_valid_paths_drop(&src, std::path::Path::new("/a/b/c")));
        assert!(!is_valid_paths_drop(&src, std::path::Path::new("/a")));
        assert!(is_valid_paths_drop(&src, std::path::Path::new("/other")));
    }
}
