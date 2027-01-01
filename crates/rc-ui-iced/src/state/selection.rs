//! Pure selection, cursor, and marquee hit-test helpers (UI-agnostic).

use std::collections::HashSet;
use std::ops::RangeInclusive;
use std::path::PathBuf;

use rc_core::PaneState;

/// Compute row index range intersecting a vertical marquee interval `[min_y, max_y]`
/// in list-content coordinates (0 = top of row 0).
pub fn marquee_row_range(
    total_rows: usize,
    row_height: f32,
    y0: f32,
    y1: f32,
) -> Option<RangeInclusive<usize>> {
    if total_rows == 0 || row_height <= 0.0 || !y0.is_finite() || !y1.is_finite() {
        return None;
    }
    let min_y = y0.min(y1).max(0.0);
    let max_y = y0.max(y1).max(0.0);
    let content_h = total_rows as f32 * row_height;
    if min_y >= content_h {
        return None;
    }
    let first = (min_y / row_height).floor() as usize;
    let last = ((max_y / row_height).floor() as usize).min(total_rows.saturating_sub(1));
    if first > last {
        None
    } else {
        Some(first..=last)
    }
}

/// Apply a marquee selection interval onto `pane` using `base` snapshot.
pub fn apply_marquee(
    pane: &mut PaneState,
    base: &HashSet<PathBuf>,
    range: Option<RangeInclusive<usize>>,
    additive: bool,
    toggle: bool,
) {
    let mut next = if additive || toggle {
        base.clone()
    } else {
        HashSet::new()
    };

    if let Some(r) = range {
        let end = *r.end();
        let entries: Vec<PathBuf> = pane
            .visible_entries()
            .enumerate()
            .skip(*r.start())
            .take(end.saturating_sub(*r.start()) + 1)
            .map(|(_, e)| e.path.clone())
            .collect();
        for path in entries {
            if toggle {
                if base.contains(&path) {
                    next.remove(&path);
                } else {
                    next.insert(path);
                }
            } else {
                next.insert(path);
            }
        }
        pane.cursor_index = end.min(pane.visible_len().saturating_sub(1));
    }

    pane.selected_paths = next;
}

/// Apply a row click using Total Commander / Explorer modifier semantics.
pub fn apply_row_click(pane: &mut PaneState, index: usize, ctrl: bool, shift: bool) {
    if index >= pane.visible_len() {
        return;
    }
    let Some(path) = pane.visible_entries().nth(index).map(|e| e.path.clone()) else {
        return;
    };
    if shift {
        pane.select_range_to(index, ctrl);
    } else if ctrl {
        if pane.selected_paths.contains(&path) {
            pane.selected_paths.remove(&path);
        } else {
            pane.selected_paths.insert(path);
        }
        pane.cursor_index = index;
        pane.selection_anchor = Some(index);
    } else {
        // Plain click moves cursor & selects only this entry (or keeps multi-select for drag).
        pane.selected_paths.clear();
        pane.cursor_index = index;
        pane.selection_anchor = Some(index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marquee_range_handles_empty_and_clamps() {
        assert_eq!(marquee_row_range(0, 24.0, 0.0, 100.0), None);
        assert_eq!(marquee_row_range(5, 24.0, 200.0, 300.0), None);
        assert_eq!(marquee_row_range(5, 24.0, 10.0, 50.0), Some(0..=2));
        assert_eq!(marquee_row_range(5, 24.0, 50.0, 10.0), Some(0..=2));
        assert_eq!(marquee_row_range(5, 24.0, 0.0, 9999.0), Some(0..=4));
    }
}
