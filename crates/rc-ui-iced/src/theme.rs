//! Visual tokens. Keep every color decision here so a "VM / low-power" theme variant
//! (no shadows, no translucency) is a one-file change.

use iced::widget::container;
use iced::{Background, Border, Color, Theme};

use crate::app::App;

pub fn app_style(_app: &App, theme: &Theme) -> iced::theme::Style {
    let p = theme.extended_palette();
    iced::theme::Style {
        background_color: p.background.base.color,
        text_color: p.background.base.text,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Normal,
    Selected,
    Cursor,
    CursorSelected,
}

/// File list row. `pane_active == false` dims the cursor so focus is obvious (TC style).
pub fn row(theme: &Theme, kind: RowKind, pane_active: bool) -> container::Style {
    let p = theme.extended_palette();
    let (bg, text) = match kind {
        RowKind::Normal => (None, p.background.base.text),
        RowKind::Selected => (None, p.danger.base.color),
        RowKind::Cursor if pane_active => (Some(p.primary.weak.color), p.primary.weak.text),
        RowKind::Cursor => (None, p.background.base.text),
        RowKind::CursorSelected if pane_active => {
            (Some(p.primary.weak.color), p.danger.strong.color)
        }
        RowKind::CursorSelected => (None, p.danger.base.color),
    };
    let border = if matches!(kind, RowKind::Cursor | RowKind::CursorSelected) && !pane_active {
        Border {
            color: p.background.strong.color,
            width: 1.0,
            radius: 2.0.into(),
        }
    } else {
        Border::default()
    };
    container::Style {
        background: bg.map(Background::Color),
        text_color: Some(text),
        border,
        ..container::Style::default()
    }
}

pub fn pane_frame(theme: &Theme, active: bool) -> container::Style {
    let p = theme.extended_palette();
    container::Style {
        border: Border {
            color: if active {
                p.primary.base.color
            } else {
                p.background.strong.color
            },
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn bar(theme: &Theme) -> container::Style {
    let p = theme.extended_palette();
    container::Style {
        background: Some(Background::Color(p.background.weak.color)),
        text_color: Some(p.background.weak.text),
        ..container::Style::default()
    }
}

pub fn tab(theme: &Theme, active: bool) -> container::Style {
    let p = theme.extended_palette();
    let (bg, text) = if active {
        (p.background.base.color, p.background.base.text)
    } else {
        (p.background.weak.color, p.background.weak.text)
    };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(text),
        border: Border {
            color: p.background.strong.color,
            width: 1.0,
            radius: 3.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn modal_backdrop(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(Color {
            a: 0.45,
            ..Color::BLACK
        })),
        ..container::Style::default()
    }
}

pub fn modal_card(theme: &Theme) -> container::Style {
    let p = theme.extended_palette();
    container::Style {
        background: Some(Background::Color(p.background.base.color)),
        text_color: Some(p.background.base.text),
        border: Border {
            color: p.background.strong.color,
            width: 1.0,
            radius: 6.0.into(),
        },
        ..container::Style::default()
    }
}
