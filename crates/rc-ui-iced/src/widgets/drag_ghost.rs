//! Floating drag badge shown near the pointer during internal file or tab drags.

use iced::widget::{container, float, text};
use iced::{Element, Vector};
use rc_core::{t, DropIntent, Locale, TextKey};

use crate::message::Message;
use crate::state::Point2;
use crate::theme;

fn clamped_offset(cursor: Point2, bounds_w: f32, bounds_h: f32, vp_w: f32, vp_h: f32) -> Vector {
    let x = (cursor.x + 14.0).clamp(4.0, (vp_w - bounds_w - 4.0).max(4.0));
    let y = (cursor.y + 14.0).clamp(4.0, (vp_h - bounds_h - 4.0).max(4.0));
    Vector::new(x, y)
}

pub fn file_drag_ghost<'a>(
    cursor: Point2,
    count: usize,
    intent: &DropIntent,
    locale: Locale,
) -> Element<'a, Message> {
    let (label, is_move) = match intent {
        DropIntent::Copy(_) => (
            format!("+ {} ({count})", t(locale, TextKey::DragCopy)),
            false,
        ),
        DropIntent::Move(_) => (
            format!("→ {} ({count})", t(locale, TextKey::DragMove)),
            true,
        ),
        DropIntent::ContextMenu(_) => (
            format!("⋮ {} ({count})", t(locale, TextKey::DragMenu)),
            false,
        ),
        DropIntent::Ignored => (format!("{count} items"), false),
    };
    let badge = container(text(label).size(12))
        .padding([4, 10])
        .style(move |th| theme::drag_badge(th, is_move));
    float(badge)
        .translate(move |bounds, viewport| {
            clamped_offset(
                cursor,
                bounds.width,
                bounds.height,
                viewport.width,
                viewport.height,
            )
        })
        .into()
}

pub fn tab_drag_ghost<'a>(cursor: Point2, label: String) -> Element<'a, Message> {
    let badge = container(text(format!("📑 {label}")).size(12))
        .padding([4, 10])
        .style(move |th| theme::drag_badge(th, false));
    float(badge)
        .translate(move |bounds, viewport| {
            clamped_offset(
                cursor,
                bounds.width,
                bounds.height,
                viewport.width,
                viewport.height,
            )
        })
        .into()
}
