//! Pure pane-bounds and drop-target hit-testing math (UI-agnostic).
//!
//! Because iced's gesture capture layer sits above both panes and declares a non-`None`
//! mouse interaction, panes receive `Cursor::Levitating` while dragging. Computing pane
//! and subfolder targets from window geometry keeps cross-pane drag-and-drop and marquee
//! selection accurate and unit-testable.

use rc_core::{ColumnKind, ExtensionColumnMode, PaneId, SplitLayout, TabWidthMode};
use rc_vfs::VfsPath;

use super::gesture::{DropTarget, Point2};
use super::AppState;

/// Combined height of GPUI's two-row top bar: `menu_bar` (32) + divider (1) +
/// `drive_bar` (30) + divider (1).
pub const TOOLBAR_HEIGHT: f32 = 64.0;
pub const MENU_BAR_HEIGHT: f32 = 32.0;
pub const DRIVE_BAR_HEIGHT: f32 = 30.0;
pub const STATUS_BAR_HEIGHT: f32 = 26.0;
pub const SIDEBAR_WIDTH: f32 = 184.0;
pub const PANE_PADDING: f32 = 4.0;
pub const SPLIT_DIVIDER_SIZE: f32 = 6.0;
/// Height of a single flush GPUI tab row.
pub const TAB_CHIP_HEIGHT: f32 = 28.0;
/// Vertical padding of the tab bar container (flush, matching GPUI).
pub const TAB_BAR_PADDING_Y: f32 = 0.0;
/// Height of the tab bar when it holds exactly one row of tabs.
pub const TAB_BAR_HEIGHT: f32 = TAB_CHIP_HEIGHT + 1.0; // + bottom hairline
/// Vertical gap between two tab rows (flush, matching GPUI).
pub const TAB_ROW_SPACING: f32 = 0.0;
/// Horizontal padding of the tab bar container (flush, matching GPUI).
pub const TAB_BAR_PADDING_X: f32 = 0.0;
/// Horizontal gap between two tabs (separated by 1px hairline).
pub const TAB_GAP: f32 = 0.0;
/// Reserved width of the trailing `+` (new tab) button.
pub const TAB_PLUS_WIDTH: f32 = 28.0;
/// Smallest width a tab may shrink to.
pub const TAB_MIN_WIDTH: f32 = 52.0;
pub const ADDRESS_BAR_HEIGHT: f32 = 26.0;
pub const LIST_HEADER_HEIGHT: f32 = 24.0;
/// Quick filter now lives inside the global `drive_bar` (matching GPUI),
/// so it adds zero height inside a pane.
pub const QUICK_FILTER_HEIGHT: f32 = 0.0;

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
    let x0 = if show_sidebar { SIDEBAR_WIDTH } else { 0.0 } + PANE_PADDING;
    let y0 = TOOLBAR_HEIGHT + PANE_PADDING;
    let total_w = (window_size.0 - x0 - PANE_PADDING).max(0.0);
    let total_h =
        (window_size.1 - TOOLBAR_HEIGHT - STATUS_BAR_HEIGHT - PANE_PADDING * 2.0).max(0.0);
    let ratio = if split_ratio.is_finite() {
        split_ratio.clamp(0.2, 0.8)
    } else {
        0.5
    };

    match split {
        SplitLayout::Vertical => {
            let lw = ((total_w - SPLIT_DIVIDER_SIZE) * ratio).round();
            let rw = (total_w - lw - SPLIT_DIVIDER_SIZE).max(0.0);
            (
                Some(Rect2::new(x0, y0, lw, total_h)),
                Some(Rect2::new(x0 + lw + SPLIT_DIVIDER_SIZE, y0, rw, total_h)),
            )
        }
        SplitLayout::Horizontal => {
            let lh = ((total_h - SPLIT_DIVIDER_SIZE) * ratio).round();
            let rh = (total_h - lh - SPLIT_DIVIDER_SIZE).max(0.0);
            (
                Some(Rect2::new(x0, y0, total_w, lh)),
                Some(Rect2::new(x0, y0 + lh + SPLIT_DIVIDER_SIZE, total_w, rh)),
            )
        }
        SplitLayout::Single => match active {
            PaneId::Left => (Some(Rect2::new(x0, y0, total_w, total_h)), None),
            PaneId::Right => (None, Some(Rect2::new(x0, y0, total_w, total_h))),
        },
    }
}

/// Y coordinate (window space) where file list rows begin inside `pane_rect`.
pub fn list_rows_top_y(pane_rect: Rect2, tab_bar_height: f32, quick_filter_visible: bool) -> f32 {
    pane_rect.y
        + tab_bar_height
        + ADDRESS_BAR_HEIGHT
        + LIST_HEADER_HEIGHT
        + if quick_filter_visible {
            QUICK_FILTER_HEIGHT
        } else {
            0.0
        }
}

/// Position of one tab inside the tab strip.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TabSlot {
    pub index: usize,
    /// Row the tab lives in (0 = first row).
    pub row: usize,
    /// X offset relative to the pane's left edge.
    pub x: f32,
    /// Width of the tab chip.
    pub width: f32,
}

/// Geometry of the tab strip of one pane.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TabStripLayout {
    pub slots: Vec<TabSlot>,
    pub rows: usize,
    /// Total height of the tab bar (including its vertical padding).
    pub height: f32,
}

impl TabStripLayout {
    fn empty() -> Self {
        Self {
            slots: Vec::new(),
            rows: 1,
            height: TAB_BAR_HEIGHT,
        }
    }
}

/// Rough width of a tab chip in `Compact` mode.
///
/// The exact width depends on the font metrics of the platform, so this is an
/// estimate: it is only used to pack tabs into rows and to hit-test them.
fn estimate_tab_width(title_len: usize, locked: bool, closable: bool, colored: bool) -> f32 {
    let mut w = title_len as f32 * 6.6;
    w += 16.0; // chip horizontal padding
    if locked {
        w += 16.0; // lock badge
    }
    if closable {
        w += 18.0; // close button
    }
    if colored {
        w += 13.0; // color dot
    }
    w
}

/// Compute the tab strip geometry of `pane`.
///
/// The layout is computed (instead of being delegated to the widget tree) so
/// that the view and the drag-and-drop hit-testing always agree on where the
/// tabs are - including the multi-row mode, where the bar is taller than a
/// single row and the pane content below it is shifted down.
pub fn tab_strip_layout(state: &AppState, pane: PaneId) -> TabStripLayout {
    let Some(rect) = pane_rect(state, pane) else {
        return TabStripLayout::empty();
    };
    let tabs = state.pane(pane).tabs.tabs();
    if tabs.is_empty() {
        return TabStripLayout::empty();
    }
    let locale = state.locale();
    let multi_row = state.config.tab_multi_row;
    let n = tabs.len();
    // Usable width of a tab row (the container padding is already excluded).
    let inner_w = (rect.width - TAB_BAR_PADDING_X * 2.0).max(60.0);
    // Absolute X (relative to the pane's left edge) beyond which a row is full.
    let row_cap = TAB_BAR_PADDING_X + inner_w;

    let widths: Vec<f32> = match state.config.tab_width_mode {
        TabWidthMode::Fixed => {
            let w = state.config.tab_fixed_width.clamp(90.0, 320.0);
            vec![w; n]
        }
        TabWidthMode::AutoFill => {
            // Total Commander style: all tabs of a row share the available width equally.
            let (rows, per_row) = if multi_row {
                let max_per_row = ((inner_w + TAB_GAP) / (TAB_MIN_WIDTH + TAB_GAP))
                    .floor()
                    .max(1.0) as usize;
                let rows = n.div_ceil(max_per_row);
                (rows, n.div_ceil(rows))
            } else {
                (1, n)
            };
            let reserve = TAB_PLUS_WIDTH;
            let gaps = TAB_GAP * (per_row.saturating_sub(1)) as f32;
            let w = ((inner_w - reserve - gaps) / per_row as f32).max(TAB_MIN_WIDTH);
            let _ = rows;
            vec![w; n]
        }
        TabWidthMode::Compact => {
            let mut ws: Vec<f32> = tabs
                .iter()
                .map(|t| {
                    let title = super::localized_tab_title(t, locale);
                    estimate_tab_width(
                        title.chars().count(),
                        t.lock_mode.is_locked(),
                        n > 1 && !t.lock_mode.is_locked(),
                        t.color != rc_core::TabColor::None,
                    )
                })
                .collect();
            if !multi_row {
                // Shrink the chips so that a single row always fits the pane.
                let gaps = TAB_GAP * (n.saturating_sub(1)) as f32;
                let total: f32 = ws.iter().sum::<f32>() + gaps;
                let room = inner_w - TAB_PLUS_WIDTH;
                if total > room && total > 0.0 {
                    let f = (room / total).max(0.0);
                    for w in ws.iter_mut() {
                        *w = (*w * f).max(TAB_MIN_WIDTH);
                    }
                }
            }
            ws
        }
    };

    let mut slots: Vec<TabSlot> = Vec::with_capacity(n);
    let mut row = 0usize;
    let mut x = TAB_BAR_PADDING_X;
    for (i, w) in widths.iter().enumerate() {
        let w = *w;
        if multi_row && i > 0 && x + w > row_cap {
            row += 1;
            x = TAB_BAR_PADDING_X;
        }
        slots.push(TabSlot {
            index: i,
            row,
            x,
            width: w,
        });
        x += w + TAB_GAP;
    }
    let rows = slots.last().map(|s| s.row + 1).unwrap_or(1);
    let height = if rows <= 1 {
        TAB_BAR_HEIGHT
    } else {
        rows as f32 * TAB_CHIP_HEIGHT
            + (rows as f32 - 1.0) * TAB_ROW_SPACING
            + TAB_BAR_PADDING_Y * 2.0
    };
    TabStripLayout {
        slots,
        rows,
        height,
    }
}

/// Height of the tab bar of `pane` (one row, or more when tabs wrap).
pub fn tab_bar_height(state: &AppState, pane: PaneId) -> f32 {
    tab_strip_layout(state, pane).height
}

/// Rectangle occupied by the pane with the given id.
pub fn pane_rect(state: &AppState, pane: PaneId) -> Option<Rect2> {
    let (left, right) = pane_rects(
        state.window_size,
        state.config.show_sidebar,
        state.model.split,
        state.config.split_ratio,
        state.model.active,
    );
    match pane {
        PaneId::Left => left,
        PaneId::Right => right,
    }
}

/// Convert a window-space pointer position to a content-space Y inside `pane`.
pub fn content_y_for_pane(
    state: &AppState,
    pane: PaneId,
    pt: Point2,
    scroll_offset_y: f32,
) -> Option<f32> {
    let rect = pane_rect(state, pane)?;
    let qf_vis = state.is_quick_filter_visible(pane);
    let top_y = list_rows_top_y(rect, tab_bar_height(state, pane), qf_vis);
    Some((pt.y - top_y + scroll_offset_y).max(0.0))
}

/// Horizontal padding of the file list rows / column header.
pub const LIST_ROW_PADDING_X: f32 = 6.0;
/// Gap between two column cells.
pub const COLUMN_SPACING: f32 = 4.0;
/// Width of the resize grip at the right edge of a column header.
pub const COLUMN_GRIP_WIDTH: f32 = 6.0;

/// Whether the extension is shown in its own column in `pane`.
///
/// The extension column is a global feature, but the effective state is always
/// derived from the pane's own column list: the extension is only rendered
/// separately if the column is actually part of the visible columns.
pub fn ext_column_separate(state: &AppState, pane: PaneId) -> bool {
    state.config.ext_column_mode == ExtensionColumnMode::Separate
        && state
            .config
            .columns(pane)
            .visible_columns
            .contains(&ColumnKind::Extension)
}

/// Total width of the file list table and the width of the (elastic) name column.
///
/// Both the view and the drag-and-drop hit-testing use this so that the rendered
/// columns and the computed column borders always agree.
pub fn list_table_width(state: &AppState, pane: PaneId) -> (f32, f32) {
    let is_drives = matches!(state.pane(pane).current_path(), VfsPath::Drives);
    let ext_separate = ext_column_separate(state, pane);
    let col_cfg = state.config.columns(pane);
    let other_cols_w = if is_drives {
        110.0 + 96.0 + 96.0 + 3.0 * COLUMN_SPACING + 12.0
    } else {
        let mut sum = 0.0;
        let mut count = 0usize;
        for &col in &col_cfg.visible_columns {
            if col == ColumnKind::Extension && !ext_separate {
                continue;
            }
            sum += col_cfg.column_width(col);
            count += 1;
        }
        sum + count as f32 * COLUMN_SPACING + 12.0
    };
    let min_name_w = 180.0;
    let pane_inner_w = pane_rect(state, pane)
        .map(|r| (r.width - 6.0).max(160.0))
        .unwrap_or(600.0);
    let table_w = pane_inner_w.max(min_name_w + other_cols_w);
    let name_col_w = (table_w - other_cols_w).max(min_name_w);
    (table_w, name_col_w)
}

/// One column of the file list header.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeaderColumn {
    /// `None` for the (fixed) name column.
    pub col: Option<ColumnKind>,
    /// X position relative to the pane's left edge.
    pub x: f32,
    pub width: f32,
}

/// Geometry of the header columns of `pane` (relative to the pane's left edge).
///
/// The first entry is always the name column, followed by the visible data
/// columns in their configured order.
pub fn header_columns(state: &AppState, pane: PaneId) -> Vec<HeaderColumn> {
    let is_drives = matches!(state.pane(pane).current_path(), VfsPath::Drives);
    let ext_separate = ext_column_separate(state, pane);
    let col_cfg = state.config.columns(pane);
    let (_, name_col_w) = list_table_width(state, pane);

    let mut cols = vec![HeaderColumn {
        col: None,
        x: LIST_ROW_PADDING_X,
        width: name_col_w,
    }];
    let mut x = LIST_ROW_PADDING_X + name_col_w + COLUMN_SPACING;
    if is_drives {
        for w in [110.0f32, 96.0, 96.0] {
            cols.push(HeaderColumn {
                col: None,
                x,
                width: w,
            });
            x += w + COLUMN_SPACING;
        }
    } else {
        for &col in &col_cfg.visible_columns {
            if col == ColumnKind::Extension && !ext_separate {
                continue;
            }
            let w = col_cfg.column_width(col);
            cols.push(HeaderColumn {
                col: Some(col),
                x,
                width: w,
            });
            x += w + COLUMN_SPACING;
        }
    }
    cols
}

/// Insertion slot of the data columns for a column drag.
///
/// `dx` is the horizontal drag distance in pixels (the current pointer position
/// minus the position where the drag started). The slot is computed the same
/// way as in the GPUI implementation: the dragged column is virtually moved by
/// `dx` and inserted before the first column whose center lies to the right of
/// the virtual center.
///
/// The result is an index into `visible_columns` (0..=len) that tells where a
/// dragged column would be inserted.
pub fn column_drop_slot(
    state: &AppState,
    pane: PaneId,
    dragged: ColumnKind,
    dx: f32,
) -> Option<usize> {
    let vis = state.config.columns(pane).visible_columns.clone();
    let cols = header_columns(state, pane);
    let dragged_col = cols.iter().find(|c| c.col == Some(dragged))?;
    let virtual_x = dragged_col.x + dragged_col.width * 0.5 + dx;
    let mut slot = vis.len();
    for c in cols.iter().filter(|c| c.col.is_some()) {
        let col = c.col.unwrap();
        let Some(idx) = vis.iter().position(|v| *v == col) else {
            continue;
        };
        let center = c.x + c.width * 0.5;
        if center > virtual_x {
            slot = idx;
            break;
        }
    }
    Some(slot)
}

/// Hit-test the breadcrumb segment below `x` (window space) in the address bar
/// of `pane`.
///
/// The width of the segments is estimated from the label length, so the hit
/// test is approximate - good enough to drop files onto an ancestor directory.
fn hit_test_breadcrumb(
    state: &AppState,
    pane: PaneId,
    x: f32,
) -> Option<(usize, std::path::PathBuf)> {
    let VfsPath::Local(path) = state.pane(pane).current_path() else {
        return None;
    };
    let segs = rc_core::breadcrumb_segments(path);
    let (ellipsis_target, visible) = rc_core::collapse_breadcrumb_segments(&segs, 6);
    let mut seg_iter = visible.into_iter();
    let mut cursor = 0.0f32;
    // "This PC" / drives button at the very left of the bar.
    cursor += 24.0 + 2.0;
    if let Some((label, target)) = seg_iter.next() {
        let w = label.chars().count() as f32 * 6.6 + 10.0;
        if x < cursor + w {
            return Some((0, target));
        }
        cursor += w + 2.0;
    }
    if let Some(target) = ellipsis_target {
        cursor += 6.0 + 2.0; // "›" separator
        let w = 16.6 + 10.0; // "…" button
        if x < cursor + w {
            return Some((1, target));
        }
        cursor += w + 2.0;
    }
    for (i, (label, target)) in seg_iter.enumerate() {
        cursor += 6.0 + 2.0; // "›" separator
        let w = label.chars().count() as f32 * 6.6 + 10.0;
        if x < cursor + w {
            return Some((i + 2, target));
        }
        cursor += w + 2.0;
    }
    None
}

/// Hit-test which drop target (if any) lies beneath `pt`.
pub fn hit_test_drop_target(
    state: &AppState,
    pt: Point2,
    scroll_offsets: [f32; 2],
) -> Option<DropTarget> {
    let candidates = [(PaneId::Left, 0usize), (PaneId::Right, 1usize)];
    let row_h = state.config.row_height.max(18.0);

    for (pane, slot) in candidates {
        let Some(rect) = pane_rect(state, pane) else {
            continue;
        };
        if !rect.contains(pt) {
            continue;
        }
        let p_state = state.pane(pane);
        let pane_dir = p_state.current_path().as_local().map(|p| p.to_path_buf())?;
        let tab_h = tab_bar_height(state, pane);

        // Tab strip: dropping onto a tab header targets that tab's directory.
        if pt.y < rect.y + tab_h {
            if let Some((hit_pane, tab_index)) = hit_test_tab(state, pt) {
                if hit_pane == pane {
                    if let Some(tab) = p_state.tabs.tabs().get(tab_index) {
                        if let Some(dir) = tab.current_path.as_local().map(|p| p.to_path_buf()) {
                            return Some(DropTarget::Tab {
                                pane,
                                tab_index,
                                target_dir: dir,
                            });
                        }
                    }
                }
            }
            return Some(DropTarget::PaneBlank {
                pane,
                target_dir: pane_dir,
            });
        }

        // Address bar: dropping onto a breadcrumb segment targets that ancestor.
        if pt.y < rect.y + tab_h + ADDRESS_BAR_HEIGHT {
            if let Some((segment_index, dir)) = hit_test_breadcrumb(state, pane, pt.x - rect.x) {
                return Some(DropTarget::Breadcrumb {
                    pane,
                    segment_index,
                    target_dir: dir,
                });
            }
            return Some(DropTarget::PaneBlank {
                pane,
                target_dir: pane_dir,
            });
        }

        let top_y = list_rows_top_y(rect, tab_h, state.is_quick_filter_visible(pane));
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
    for pane in [PaneId::Left, PaneId::Right] {
        let Some(rect) = pane_rect(state, pane) else {
            continue;
        };
        if pt.x < rect.x || pt.x > rect.x + rect.width {
            continue;
        }
        let layout = tab_strip_layout(state, pane);
        if layout.slots.is_empty() {
            return None;
        }
        let rel_x = pt.x - rect.x;
        // Which row of the strip is the pointer on?
        let row = if layout.rows <= 1 {
            0
        } else {
            let rel_y = pt.y - rect.y - TAB_BAR_PADDING_Y;
            let row = (rel_y / (TAB_CHIP_HEIGHT + TAB_ROW_SPACING))
                .floor()
                .max(0.0) as usize;
            row.min(layout.rows - 1)
        };
        let row_top = rect.y + TAB_BAR_PADDING_Y + row as f32 * (TAB_CHIP_HEIGHT + TAB_ROW_SPACING);
        if pt.y < row_top || pt.y > row_top + TAB_CHIP_HEIGHT {
            continue;
        }
        for slot in &layout.slots {
            if slot.row != row {
                continue;
            }
            if rel_x >= slot.x && rel_x <= slot.x + slot.width {
                return Some((pane, slot.index));
            }
        }
        // Inside the strip but not on a tab (e.g. the `+` button).
        return None;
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
        assert_eq!(l.x, PANE_PADDING);
        assert_eq!(l.width, 493.0);
        assert_eq!(r.x, PANE_PADDING + 493.0 + SPLIT_DIVIDER_SIZE);
        assert_eq!(r.width, 493.0);

        let (ls, _) = pane_rects(
            (1000.0, 600.0),
            true,
            SplitLayout::Vertical,
            0.5,
            PaneId::Left,
        );
        assert_eq!(ls.unwrap().x, SIDEBAR_WIDTH + PANE_PADDING);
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
