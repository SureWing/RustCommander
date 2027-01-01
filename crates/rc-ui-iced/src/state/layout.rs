//! Pure pane-bounds and drop-target hit-testing math (UI-agnostic).
//!
//! Because iced's gesture capture layer sits above both panes and declares a non-`None`
//! mouse interaction, panes receive `Cursor::Levitating` while dragging. Computing pane
//! and subfolder targets from window geometry keeps cross-pane drag-and-drop and marquee
//! selection accurate and unit-testable.

use rc_core::{PaneId, SplitLayout};

use super::gesture::{DropTarget, Point2};
use super::AppState;

pub const TOOLBAR_HEIGHT: f32 = 34.0;
pub const STATUS_BAR_HEIGHT: f32 = 24.0;
pub const SIDEBAR_WIDTH: f32 = 190.0;
pub const TAB_BAR_HEIGHT: f32 = 28.0;
pub const ADDRESS_BAR_HEIGHT: f32 = 28.0;
pub const LIST_HEADER_HEIGHT: f32 = 24.0;
pub const QUICK_FILTER_HEIGHT: f32 = 28.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect2 {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect2 {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn contains(&self, pt: Point2) -> bool {
        pt.x >= self.x
            && pt.x <= self.x + self.width
            && pt.y >= self.y
            && pt.y <= self.y + self.height
    }
}

/// Compute screen rectangles of left and right panes inside the window.
pub fn pane_rects(
    window_size: (f32, f32),
    show_sidebar: bool,
    split: SplitLayout,
    split_ratio: f32,
    active: PaneId,
) -> (Option<Rect2>, Option<Rect2>) {
    let x0 = if show_sidebar { SIDEBAR_WIDTH } else { 0.0 };
    let y0 = TOOLBAR_HEIGHT;
    let total_w = (window_size.0 - x0).max(0.0);
    let total_h = (window_size.1 - TOOLBAR_HEIGHT - STATUS_BAR_HEIGHT).max(0.0);
    let ratio = if split_ratio.is_finite() {
        split_ratio.clamp(0.2, 0.8)
    } else {
        0.5
    };

    match split {
        SplitLayout::Vertical => {
            let lw = (total_w * ratio).round();
            let rw = (total_w - lw - 1.0).max(0.0);
            (
                Some(Rect2::new(x0, y0, lw, total_h)),
                Some(Rect2::new(x0 + lw + 1.0, y0, rw, total_h)),
            )
        }
        SplitLayout::Horizontal => {
            let lh = (total_h * ratio).round();
            let rh = (total_h - lh - 1.0).max(0.0);
            (
                Some(Rect2::new(x0, y0, total_w, lh)),
                Some(Rect2::new(x0, y0 + lh + 1.0, total_w, rh)),
            )
        }
        SplitLayout::Single => match active {
            PaneId::Left => (Some(Rect2::new(x0, y0, total_w, total_h)), None),
            PaneId::Right => (None, Some(Rect2::new(x0, y0, total_w, total_h))),
        },
    }
}

/// Y coordinate (window space) where file list rows begin inside `pane_rect`.
pub fn list_rows_top_y(pane_rect: Rect2, quick_filter_visible: bool) -> f32 {
    pane_rect.y
        + TAB_BAR_HEIGHT
        + ADDRESS_BAR_HEIGHT
        + LIST_HEADER_HEIGHT
        + if quick_filter_visible {
            QUICK_FILTER_HEIGHT
        } else {
            0.0
        }
}

/// Convert a window-space pointer position to a content-space Y inside `pane`.
pub fn content_y_for_pane(
    state: &AppState,
    pane: PaneId,
    pt: Point2,
    scroll_offset_y: f32,
) -> Option<f32> {
    let (left, right) = pane_rects(
        state.window_size,
        state.config.show_sidebar,
        state.model.split,
        state.config.split_ratio,
        state.model.active,
    );
    let rect = match pane {
        PaneId::Left => left?,
        PaneId::Right => right?,
    };
    let qf_vis = state.is_quick_filter_visible(pane);
    let top_y = list_rows_top_y(rect, qf_vis);
    Some((pt.y - top_y + scroll_offset_y).max(0.0))
}

/// Hit-test which drop target (if any) lies beneath `pt`.
pub fn hit_test_drop_target(
    state: &AppState,
    pt: Point2,
    scroll_offsets: [f32; 2],
) -> Option<DropTarget> {
    let (left, right) = pane_rects(
        state.window_size,
        state.config.show_sidebar,
        state.model.split,
        state.config.split_ratio,
        state.model.active,
    );
    let candidates = [(PaneId::Left, left, 0usize), (PaneId::Right, right, 1usize)];
    let row_h = state.config.row_height.max(18.0);

    for (pane, maybe_rect, slot) in candidates {
        let Some(rect) = maybe_rect else {
            continue;
        };
        if !rect.contains(pt) {
            continue;
        }
        let p_state = state.pane(pane);
        let pane_dir = p_state.current_path().as_local().map(|p| p.to_path_buf())?;
        let top_y = list_rows_top_y(rect, state.is_quick_filter_visible(pane));
        if pt.y >= top_y {
            let cy = pt.y - top_y + scroll_offsets[slot];
            let idx = (cy / row_h).floor() as usize;
            if let Some(entry) = p_state.visible_entries().nth(idx) {
                if entry.is_dir() {
                    return Some(DropTarget::Subfolder {
                        pane,
                        target_dir: entry.path.clone(),
                    });
                }
            }
        }
        return Some(DropTarget::PaneBlank {
            pane,
            target_dir: pane_dir,
        });
    }
    None
}

/// Hit-test which tab header lies beneath `pt` (for tab reorder & cross-pane drag).
pub fn hit_test_tab(state: &AppState, pt: Point2) -> Option<(PaneId, usize)> {
    let (left, right) = pane_rects(
        state.window_size,
        state.config.show_sidebar,
        state.model.split,
        state.config.split_ratio,
        state.model.active,
    );
    let candidates = [(PaneId::Left, left), (PaneId::Right, right)];
    let pad_x = 4.0;
    let gap = 3.0;
    let plus_w = 24.0;

    for (pane, maybe_rect) in candidates {
        let Some(rect) = maybe_rect else {
            continue;
        };
        if pt.x < rect.x || pt.x > rect.x + rect.width {
            continue;
        }
        if pt.y < rect.y || pt.y > rect.y + TAB_BAR_HEIGHT {
            continue;
        }
        let tabs = state.pane(pane).tabs.tabs();
        if tabs.is_empty() {
            return None;
        }
        let avail_w = (rect.width - pad_x * 2.0 - plus_w).max(60.0);
        let rel_x = (pt.x - rect.x - pad_x).max(0.0);
        let idx = match state.config.tab_width_mode {
            rc_core::TabWidthMode::Fixed => {
                let step = state.config.tab_fixed_width.clamp(90.0, 320.0) + gap;
                ((rel_x / step).floor() as usize).min(tabs.len().saturating_sub(1))
            }
            _ => {
                let slot = (avail_w / tabs.len() as f32).max(48.0);
                ((rel_x / slot).floor() as usize).min(tabs.len().saturating_sub(1))
            }
        };
        return Some((pane, idx));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_rects_split_vertically_with_optional_sidebar() {
        let (l, r) = pane_rects(
            (1000.0, 600.0),
            false,
            SplitLayout::Vertical,
            0.5,
            PaneId::Left,
        );
        let l = l.unwrap();
        let r = r.unwrap();
        assert_eq!(l.x, 0.0);
        assert_eq!(l.width, 500.0);
        assert_eq!(r.x, 501.0);
        assert_eq!(r.width, 499.0);

        let (ls, _) = pane_rects(
            (1000.0, 600.0),
            true,
            SplitLayout::Vertical,
            0.5,
            PaneId::Left,
        );
        assert_eq!(ls.unwrap().x, SIDEBAR_WIDTH);
    }

    #[test]
    fn pane_rects_single_mode_only_returns_active() {
        let (l, r) = pane_rects(
            (1000.0, 600.0),
            false,
            SplitLayout::Single,
            0.5,
            PaneId::Right,
        );
        assert!(l.is_none());
        assert!(r.is_some());
    }
}
