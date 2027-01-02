//! 1:1 GPUI replica floating drag badges (`FileDragPayload` & `TabDragPayload`).

use iced::widget::{column, container, float, row, text};
use iced::{Alignment, Color, Element, Vector};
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
    let label = if locale == Locale::ZhCn {
        format!("{count} 项")
    } else {
        format!("{count} items")
    };
    let (border_hex, badge_bg_hex, badge_text, target_name) = match intent {
        DropIntent::Copy(dir) => (
            0x3fb950u32,
            0x238636u32,
            Some(t(locale, TextKey::DragCopy)),
            dir.file_name().map(|n| n.to_string_lossy().into_owned()),
        ),
        DropIntent::Move(dir) => (
            0xf0883eu32,
            0xc66a18u32,
            Some(t(locale, TextKey::DragMove)),
            dir.file_name().map(|n| n.to_string_lossy().into_owned()),
        ),
        DropIntent::ContextMenu(dir) => (
            0x4c8dffu32,
            0x2563ebu32,
            Some(t(locale, TextKey::DragMenu)),
            dir.file_name().map(|n| n.to_string_lossy().into_owned()),
        ),
        DropIntent::Ignored => (0x5a6375u32, 0x3b4252u32, None, None),
    };

    let mut top_row = row![].spacing(6).align_y(Alignment::Center);
    if let Some(bt) = badge_text {
        top_row = top_row.push(
            container(text(bt).size(11.5).color(Color::WHITE))
                .padding([1, 6])
                .style(move |_| theme::drag_pill(badge_bg_hex)),
        );
    }
    top_row = top_row.push(
        text(label)
            .size(12.0)
            .color(Color::from_rgb8(0xf0, 0xf4, 0xf8)),
    );

    let bottom_text = if let Some(target) = target_name {
        text(format!("→ {target}"))
            .size(11.0)
            .color(Color::from_rgb8(0xd8, 0xde, 0xe9))
    } else {
        text(t(locale, TextKey::DragHintPickTarget))
            .size(11.0)
            .color(Color::from_rgb8(0x9a, 0xa5, 0xb8))
    };

    let card = container(column![top_row, bottom_text].spacing(3))
        .padding([6, 10])
        .style(move |_| theme::drag_card(border_hex));

    float(card)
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
    let badge = container(
        text(label)
            .size(12)
            .color(Color::from_rgb8(0xf0, 0xf4, 0xf8)),
    )
    .padding([5, 10])
    .style(|_| theme::drag_card(0x4c8dff));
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
