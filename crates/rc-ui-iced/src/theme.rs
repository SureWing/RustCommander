//! Visual tokens ported faithfully from legacy GPUI `rc-ui/src/theme.rs`.

use iced::widget::{button, container};
use iced::{Background, Border, Color, Theme};
use rc_core::{TabColor, ThemeMode};

use crate::app::App;

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_window: Color,
    pub bg_panel: Color,
    pub bg_header: Color,
    pub bg_header_active: Color,
    pub bg_row_alt: Color,
    pub bg_row_hover: Color,
    pub bg_row_selected: Color,
    pub bg_row_selected_hover: Color,
    pub bg_row_selected_inactive: Color,
    pub bg_row_selected_inactive_hover: Color,
    pub bg_cursor_ring: Color,
    pub bg_tab_active: Color,
    pub bg_tab_active_inactive_pane: Color,
    pub bg_tab_inactive: Color,
    pub border_tab_active_inactive_pane: Color,
    pub text_tab_active: Color,
    pub text_tab_active_inactive_pane: Color,
    pub text_tab_inactive: Color,
    pub bg_button: Color,
    pub bg_button_hover: Color,
    pub bg_button_active: Color,
    pub bg_drop_highlight: Color,
    pub drop_copy_border: Color,
    pub drop_copy_bg: Color,
    pub drop_copy_badge_bg: Color,
    pub drop_move_border: Color,
    pub drop_move_bg: Color,
    pub drop_move_badge_bg: Color,
    pub badge_text: Color,
    pub border: Color,
    pub border_active: Color,
    pub text_primary: Color,
    pub text_secondary: Color,
    pub text_muted: Color,
    pub text_on_selected: Color,
    pub text_on_selected_muted: Color,
    pub accent: Color,
    pub danger: Color,
    pub danger_bg: Color,
    pub warning: Color,
    pub success: Color,
    pub folder_icon: Color,
    pub folder_icon_on_selected: Color,
    pub file_icon: Color,
}

const fn rgb(hex: u32) -> Color {
    Color {
        r: ((hex >> 16) & 0xff) as f32 / 255.0,
        g: ((hex >> 8) & 0xff) as f32 / 255.0,
        b: (hex & 0xff) as f32 / 255.0,
        a: 1.0,
    }
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg_window: rgb(0x16181d),
                bg_panel: rgb(0x1c1f26),
                bg_header: rgb(0x232730),
                bg_header_active: rgb(0x2a2f3a),
                bg_row_alt: rgb(0x1f222a),
                bg_row_hover: rgb(0x2a2f3a),
                bg_row_selected: rgb(0x2b5fc7),
                bg_row_selected_hover: rgb(0x366dd8),
                bg_row_selected_inactive: rgb(0x273852),
                bg_row_selected_inactive_hover: rgb(0x304564),
                bg_cursor_ring: rgb(0x4c8dff),
                bg_tab_active: rgb(0x273a5a),
                bg_tab_active_inactive_pane: rgb(0x242934),
                bg_tab_inactive: rgb(0x13161c),
                border_tab_active_inactive_pane: rgb(0x4c576b),
                text_tab_active: rgb(0xf8fafc),
                text_tab_active_inactive_pane: rgb(0xd1d7e2),
                text_tab_inactive: rgb(0x8c96a8),
                bg_button: rgb(0x282d38),
                bg_button_hover: rgb(0x343b49),
                bg_button_active: rgb(0x3b4861),
                bg_drop_highlight: rgb(0x1f4f3c),
                drop_copy_border: rgb(0x3fb950),
                drop_copy_bg: rgb(0x163826),
                drop_copy_badge_bg: rgb(0x238636),
                drop_move_border: rgb(0xf0883e),
                drop_move_bg: rgb(0x3d2814),
                drop_move_badge_bg: rgb(0x9a4e00),
                badge_text: rgb(0xffffff),
                border: rgb(0x2d323e),
                border_active: rgb(0x4c8dff),
                text_primary: rgb(0xe6e9ef),
                text_secondary: rgb(0xa7b0c0),
                text_muted: rgb(0x9aa4b5),
                text_on_selected: rgb(0xffffff),
                text_on_selected_muted: rgb(0xdbeafe),
                accent: rgb(0x4c8dff),
                danger: rgb(0xe86b7c),
                danger_bg: rgb(0xb83244),
                warning: rgb(0xe3b341),
                success: rgb(0x3fb950),
                folder_icon: rgb(0xe8b34b),
                folder_icon_on_selected: rgb(0xfde047),
                file_icon: rgb(0x8b949e),
            },
            ThemeMode::Light => Self {
                bg_window: rgb(0xf1f3f6),
                bg_panel: rgb(0xffffff),
                bg_header: rgb(0xe9ecf2),
                bg_header_active: rgb(0xdde3ee),
                bg_row_alt: rgb(0xf7f8fa),
                bg_row_hover: rgb(0xeef2f8),
                bg_row_selected: rgb(0x2563eb),
                bg_row_selected_hover: rgb(0x1d4ed8),
                bg_row_selected_inactive: rgb(0xcfe0fc),
                bg_row_selected_inactive_hover: rgb(0xbfd4f9),
                bg_cursor_ring: rgb(0x2563eb),
                bg_tab_active: rgb(0xdbeafe),
                bg_tab_active_inactive_pane: rgb(0xeef1f6),
                bg_tab_inactive: rgb(0xe4e8f0),
                border_tab_active_inactive_pane: rgb(0x94a3b8),
                text_tab_active: rgb(0x1e3a8a),
                text_tab_active_inactive_pane: rgb(0x334155),
                text_tab_inactive: rgb(0x4b5563),
                bg_button: rgb(0xe4e8f0),
                bg_button_hover: rgb(0xd4dae6),
                bg_button_active: rgb(0xc4d3f5),
                bg_drop_highlight: rgb(0xcdf5dd),
                drop_copy_border: rgb(0x15803d),
                drop_copy_bg: rgb(0xdcfce7),
                drop_copy_badge_bg: rgb(0x15803d),
                drop_move_border: rgb(0xd97706),
                drop_move_bg: rgb(0xfef3c7),
                drop_move_badge_bg: rgb(0x9a4e00),
                badge_text: rgb(0xffffff),
                border: rgb(0xd0d7e2),
                border_active: rgb(0x2563eb),
                text_primary: rgb(0x1e2430),
                text_secondary: rgb(0x4b5563),
                text_muted: rgb(0x596273),
                text_on_selected: rgb(0xffffff),
                text_on_selected_muted: rgb(0xdbeafe),
                accent: rgb(0x2563eb),
                danger: rgb(0xb82d3d),
                danger_bg: rgb(0xc93b4b),
                warning: rgb(0x9a6700),
                success: rgb(0x1a7f37),
                folder_icon: rgb(0xd98a1c),
                folder_icon_on_selected: rgb(0xfde047),
                file_icon: rgb(0x64748b),
            },
        }
    }

    pub fn from_theme(theme: &Theme) -> Self {
        if theme.extended_palette().is_dark {
            Self::for_mode(ThemeMode::Dark)
        } else {
            Self::for_mode(ThemeMode::Light)
        }
    }
}

pub fn tab_color(color: TabColor) -> Option<Color> {
    match color {
        TabColor::None => None,
        TabColor::Blue => Some(rgb(0x4c8dff)),
        TabColor::Green => Some(rgb(0x3fb950)),
        TabColor::Amber => Some(rgb(0xe3b341)),
        TabColor::Red => Some(rgb(0xe05d6f)),
        TabColor::Purple => Some(rgb(0xa371f7)),
        TabColor::Teal => Some(rgb(0x39c5cf)),
    }
}

pub fn app_style(_app: &App, theme: &Theme) -> iced::theme::Style {
    let pal = Palette::from_theme(theme);
    iced::theme::Style {
        background_color: pal.bg_window,
        text_color: pal.text_primary,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Normal,
    Selected,
    Cursor,
    CursorSelected,
}

/// File list row styling with zebra stripes, cut dimming, cursor ring, and active/inactive contrast.
pub fn row_ex(
    theme: &Theme,
    kind: RowKind,
    pane_active: bool,
    alt: bool,
    is_cut: bool,
    drop_target_mode: Option<bool>,
) -> container::Style {
    let mut style = row(theme, kind, pane_active, alt, drop_target_mode);
    if is_cut && drop_target_mode.is_none() {
        if let Some(tc) = &mut style.text_color {
            tc.a *= 0.55;
        }
    }
    style
}

/// File list row styling with zebra stripes, cursor ring, and active/inactive contrast.
pub fn row(
    theme: &Theme,
    kind: RowKind,
    pane_active: bool,
    alt: bool,
    drop_target_mode: Option<bool>, // Some(true) = copy, Some(false) = move
) -> container::Style {
    let pal = Palette::from_theme(theme);
    if let Some(is_copy) = drop_target_mode {
        let (border_c, bg_c) = if is_copy {
            (pal.drop_copy_border, pal.drop_copy_bg)
        } else {
            (pal.drop_move_border, pal.drop_move_bg)
        };
        return container::Style {
            background: Some(Background::Color(bg_c)),
            text_color: Some(pal.text_primary),
            border: Border {
                color: border_c,
                width: 1.5,
                radius: 2.0.into(),
            },
            ..container::Style::default()
        };
    }

    let (bg, text, border_c) = match kind {
        RowKind::Normal => (
            if alt {
                Some(pal.bg_row_alt)
            } else {
                Some(pal.bg_panel)
            },
            pal.text_primary,
            None,
        ),
        RowKind::Selected | RowKind::CursorSelected if pane_active => (
            Some(pal.bg_row_selected),
            pal.text_on_selected,
            (kind == RowKind::CursorSelected).then_some(pal.bg_cursor_ring),
        ),
        RowKind::Selected | RowKind::CursorSelected => (
            Some(pal.bg_row_selected_inactive),
            pal.text_primary,
            (kind == RowKind::CursorSelected).then_some(pal.border_tab_active_inactive_pane),
        ),
        RowKind::Cursor if pane_active => (Some(pal.bg_row_hover), pal.text_primary, None),
        RowKind::Cursor => (
            if alt {
                Some(pal.bg_row_alt)
            } else {
                Some(pal.bg_panel)
            },
            pal.text_primary,
            Some(pal.border_tab_active_inactive_pane),
        ),
    };

    container::Style {
        background: bg.map(Background::Color),
        text_color: Some(text),
        border: Border {
            color: border_c.unwrap_or(Color::TRANSPARENT),
            width: if border_c.is_some() { 1.0 } else { 0.0 },
            radius: 4.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn pane_frame(theme: &Theme, active: bool, drop_mode: Option<bool>) -> container::Style {
    let pal = Palette::from_theme(theme);
    let (border_c, width, bg) = if let Some(is_copy) = drop_mode {
        if is_copy {
            (pal.drop_copy_border, 2.0, pal.drop_copy_bg)
        } else {
            (pal.drop_move_border, 2.0, pal.drop_move_bg)
        }
    } else if active {
        (pal.border_active, 1.5, pal.bg_panel)
    } else {
        (pal.border, 1.0, pal.bg_panel)
    };
    container::Style {
        background: Some(Background::Color(bg)),
        border: Border {
            color: border_c,
            width,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn bar(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_header)),
        text_color: Some(pal.text_primary),
        border: Border {
            color: pal.border,
            width: 0.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn sidebar(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_header)),
        text_color: Some(pal.text_primary),
        border: Border {
            color: pal.border,
            width: 0.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn toolbar_row(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_header)),
        text_color: Some(pal.text_primary),
        border: Border::default(),
        ..container::Style::default()
    }
}

pub fn drive_row(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_window)),
        text_color: Some(pal.text_primary),
        border: Border::default(),
        ..container::Style::default()
    }
}

pub fn hairline(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.border)),
        ..container::Style::default()
    }
}

pub fn accent_bar(color: Color) -> container::Style {
    container::Style {
        background: Some(Background::Color(color)),
        ..container::Style::default()
    }
}

pub fn tab_strip(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_tab_inactive)),
        text_color: Some(pal.text_tab_inactive),
        ..container::Style::default()
    }
}

pub fn address_bar(theme: &Theme, active: bool) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(if active {
            pal.bg_header_active
        } else {
            pal.bg_header
        })),
        text_color: Some(pal.text_primary),
        ..container::Style::default()
    }
}

pub fn gpui_toolbar_button(theme: &Theme, status: button::Status, active: bool) -> button::Style {
    let pal = Palette::from_theme(theme);
    let bg = match status {
        button::Status::Hovered => pal.bg_button_hover,
        button::Status::Pressed => pal.bg_button_active,
        button::Status::Disabled => pal.bg_header,
        button::Status::Active => {
            if active {
                pal.bg_button_active
            } else {
                pal.bg_button
            }
        }
    };
    let text = match status {
        button::Status::Disabled => pal.text_muted,
        _ => pal.text_primary,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: text,
        border: Border {
            color: Color::TRANSPARENT,
            width: 0.0,
            radius: 4.0.into(),
        },
        ..button::Style::default()
    }
}

pub fn gpui_ghost_button(theme: &Theme, status: button::Status) -> button::Style {
    let pal = Palette::from_theme(theme);
    let (bg, text) = match status {
        button::Status::Hovered => (Some(pal.bg_button_hover), pal.text_primary),
        button::Status::Pressed => (Some(pal.bg_button_active), pal.text_primary),
        button::Status::Disabled => (None, pal.text_muted),
        button::Status::Active => (None, pal.text_primary),
    };
    button::Style {
        background: bg.map(Background::Color),
        text_color: text,
        border: Border {
            radius: 3.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

pub fn gpui_sidebar_item(theme: &Theme, status: button::Status) -> button::Style {
    let pal = Palette::from_theme(theme);
    let bg = match status {
        button::Status::Hovered => Some(pal.bg_row_hover),
        button::Status::Pressed => Some(pal.bg_button_active),
        _ => None,
    };
    button::Style {
        background: bg.map(Background::Color),
        text_color: pal.text_primary,
        border: Border {
            radius: 3.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
    }
}

pub fn pill_badge(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_button_active)),
        text_color: Some(pal.accent),
        border: Border {
            radius: 999.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

pub fn splitter_grip(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.border)),
        border: Border {
            radius: 999.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

pub fn tab(
    theme: &Theme,
    is_active: bool,
    pane_active: bool,
    drop_highlight: bool,
) -> container::Style {
    let pal = Palette::from_theme(theme);
    let (bg, text, border_c, border_w) = if drop_highlight {
        (
            pal.drop_copy_bg,
            pal.text_primary,
            pal.drop_copy_border,
            2.0,
        )
    } else if is_active && pane_active {
        (
            pal.bg_tab_active,
            pal.text_tab_active,
            Color::TRANSPARENT,
            0.0,
        )
    } else if is_active {
        (
            pal.bg_tab_active_inactive_pane,
            pal.text_tab_active_inactive_pane,
            Color::TRANSPARENT,
            0.0,
        )
    } else {
        (
            pal.bg_tab_inactive,
            pal.text_tab_inactive,
            Color::TRANSPARENT,
            0.0,
        )
    };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(text),
        border: Border {
            color: border_c,
            width: border_w,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn header_bar(theme: &Theme, active: bool) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(if active {
            pal.bg_header_active
        } else {
            pal.bg_header
        })),
        text_color: Some(pal.text_secondary),
        border: Border {
            color: pal.border,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..container::Style::default()
    }
}

pub fn panel_box(theme: &Theme) -> container::Style {
    header_bar(theme, false)
}

pub fn flat_button(theme: &Theme, status: button::Status) -> button::Style {
    let pal = Palette::from_theme(theme);
    let bg = match status {
        button::Status::Hovered => pal.bg_button_hover,
        button::Status::Pressed => pal.bg_button_active,
        button::Status::Disabled => pal.bg_header,
        button::Status::Active => pal.bg_button,
    };
    let text = match status {
        button::Status::Disabled => pal.text_muted,
        _ => pal.text_primary,
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: text,
        border: Border {
            color: pal.border,
            width: 1.0,
            radius: 3.0.into(),
        },
        ..button::Style::default()
    }
}

pub fn primary_button(theme: &Theme, status: button::Status) -> button::Style {
    let pal = Palette::from_theme(theme);
    let (bg, text_c, border_c) = match status {
        button::Status::Hovered => (pal.border_active, pal.badge_text, pal.accent),
        button::Status::Pressed => (pal.bg_row_selected, pal.badge_text, pal.accent),
        button::Status::Disabled => (pal.bg_header, pal.text_muted, pal.border),
        button::Status::Active => (pal.accent, pal.badge_text, pal.accent),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: text_c,
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..button::Style::default()
    }
}

pub fn danger_button(theme: &Theme, status: button::Status) -> button::Style {
    let pal = Palette::from_theme(theme);
    let (bg, text_c, border_c) = match status {
        button::Status::Hovered => (pal.danger, pal.badge_text, pal.danger),
        button::Status::Disabled => (pal.bg_header, pal.text_muted, pal.border),
        _ => (pal.danger_bg, pal.badge_text, pal.danger_bg),
    };
    button::Style {
        background: Some(Background::Color(bg)),
        text_color: text_c,
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 4.0.into(),
        },
        ..button::Style::default()
    }
}

pub fn menu_item_button(theme: &Theme, status: button::Status) -> button::Style {
    let pal = Palette::from_theme(theme);
    let (bg, text) = match status {
        button::Status::Hovered | button::Status::Pressed => {
            (Some(pal.bg_row_selected), pal.text_on_selected)
        }
        button::Status::Disabled => (None, pal.text_muted),
        button::Status::Active => (None, pal.text_primary),
    };
    button::Style {
        background: bg.map(Background::Color),
        text_color: text,
        border: Border {
            radius: 3.0.into(),
            ..Border::default()
        },
        ..button::Style::default()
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
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_panel)),
        text_color: Some(pal.text_primary),
        border: Border {
            color: pal.border,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: iced::Shadow {
            color: Color {
                a: 0.45,
                ..Color::BLACK
            },
            offset: iced::Vector::new(0.0, 8.0),
            blur_radius: 24.0,
        },
        ..container::Style::default()
    }
}

pub fn menu_card(theme: &Theme) -> container::Style {
    let pal = Palette::from_theme(theme);
    container::Style {
        background: Some(Background::Color(pal.bg_panel)),
        text_color: Some(pal.text_primary),
        border: Border {
            color: pal.border,
            width: 1.0,
            radius: 6.0.into(),
        },
        shadow: iced::Shadow {
            color: Color {
                a: 0.4,
                ..Color::BLACK
            },
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..container::Style::default()
    }
}

pub fn toast_card(theme: &Theme, is_error: bool) -> container::Style {
    let pal = Palette::from_theme(theme);
    let border_c = if is_error { pal.danger } else { pal.success };
    container::Style {
        background: Some(Background::Color(pal.bg_panel)),
        text_color: Some(pal.text_primary),
        border: Border {
            color: border_c,
            width: 1.0,
            radius: 8.0.into(),
        },
        shadow: iced::Shadow {
            color: Color {
                a: 0.35,
                ..Color::BLACK
            },
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 14.0,
        },
        ..container::Style::default()
    }
}

pub fn drag_card(border_hex: u32) -> container::Style {
    container::Style {
        background: Some(Background::Color(rgb(0x1b2029))),
        text_color: Some(rgb(0xf0f4f8)),
        border: Border {
            color: rgb(border_hex),
            width: 2.0,
            radius: 6.0.into(),
        },
        shadow: iced::Shadow {
            color: Color {
                a: 0.4,
                ..Color::BLACK
            },
            offset: iced::Vector::new(0.0, 4.0),
            blur_radius: 12.0,
        },
        ..container::Style::default()
    }
}

pub fn drag_pill(bg_hex: u32) -> container::Style {
    container::Style {
        background: Some(Background::Color(rgb(bg_hex))),
        text_color: Some(rgb(0xffffff)),
        border: Border {
            radius: 4.0.into(),
            ..Border::default()
        },
        ..container::Style::default()
    }
}

pub fn drag_badge(theme: &Theme, is_move: bool) -> container::Style {
    let pal = Palette::from_theme(theme);
    let bg = if is_move {
        pal.drop_move_badge_bg
    } else {
        pal.drop_copy_badge_bg
    };
    container::Style {
        background: Some(Background::Color(bg)),
        text_color: Some(pal.badge_text),
        border: Border {
            color: pal.badge_text,
            width: 1.0,
            radius: 10.0.into(),
        },
        ..container::Style::default()
    }
}
