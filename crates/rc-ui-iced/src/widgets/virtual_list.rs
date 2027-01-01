//! Fixed-row-height list virtualization math (pure, toolkit-independent).
//!
//! iced 0.14 has no built-in `uniform_list`, so `view::file_list` renders
//! `[top spacer][visible rows][bottom spacer]` inside a `scrollable`, using these helpers.
//! Only ~viewport/row_height rows are ever built, so 100k-entry folders stay cheap —
//! important for the pure-CPU `tiny-skia` renderer on GPU-less VMs.

use std::ops::Range;

/// Rows rendered above/below the viewport to avoid blank flashes while scrolling.
pub const OVERSCAN: usize = 8;

/// Index range of rows to build for the given scroll state.
pub fn visible_range(total: usize, row_h: f32, offset_y: f32, viewport_h: f32) -> Range<usize> {
    if total == 0 || row_h <= 0.0 {
        return 0..0;
    }
    // Before the first on_scroll callback we don't know the viewport height yet.
    let viewport_h = if viewport_h > 0.0 { viewport_h } else { 2000.0 };
    let first = (offset_y.max(0.0) / row_h).floor() as usize;
    let count = (viewport_h / row_h).ceil() as usize + 1;
    let start = first.saturating_sub(OVERSCAN).min(total);
    let end = first
        .saturating_add(count)
        .saturating_add(OVERSCAN)
        .min(total);
    start..end
}

/// New scroll offset that brings `index` fully into view, or `None` if already visible.
pub fn scroll_to_reveal(index: usize, row_h: f32, offset_y: f32, viewport_h: f32) -> Option<f32> {
    if viewport_h <= 0.0 {
        return None;
    }
    let top = index as f32 * row_h;
    let bottom = top + row_h;
    if top < offset_y {
        Some(top)
    } else if bottom > offset_y + viewport_h {
        Some((bottom - viewport_h).max(0.0))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_is_clamped_and_overscanned() {
        assert_eq!(visible_range(0, 20.0, 0.0, 400.0), 0..0);
        assert_eq!(visible_range(5, 20.0, 0.0, 400.0), 0..5);
        let r = visible_range(10_000, 20.0, 2000.0, 400.0);
        assert_eq!(r.start, 100 - OVERSCAN);
        assert_eq!(r.end, 100 + 21 + OVERSCAN);
    }

    #[test]
    fn reveal_scrolls_minimally() {
        assert_eq!(scroll_to_reveal(5, 20.0, 0.0, 400.0), None);
        assert_eq!(scroll_to_reveal(2, 20.0, 100.0, 400.0), Some(40.0));
        assert_eq!(scroll_to_reveal(30, 20.0, 0.0, 400.0), Some(220.0));
    }
}
