//! Floating drag badge shown near the pointer during internal file or tab drags.

use iced::widget::{container, float, text};
use iced::{Element, Vector};
use rc_core::{t, DropIntent, Locale, TextKey};

use crate::message::Message;
use crate::state::Point2;
use crate::theme;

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
        .translate(move |_bounds, _viewport| Vector::new(cursor.x + 14.0, cursor.y + 14.0))
        .into()
}

pub fn tab_drag_ghost<'a>(cursor: Point2, label: String) -> Element<'a, Message> {
    let badge = container(text(format!("📑 {label}")).size(12))
        .padding([4, 10])
        .style(move |th| theme::drag_badge(th, false));
    float(badge)
        .translate(move |_bounds, _viewport| Vector::new(cursor.x + 12.0, cursor.y + 12.0))
        .into()
}
