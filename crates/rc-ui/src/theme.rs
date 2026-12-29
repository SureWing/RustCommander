use gpui::{rgb, App, Hsla, Window};
use rc_core::{TabColor, ThemeMode};

pub fn sync_component_theme(mode: ThemeMode, window: Option<&mut Window>, cx: &mut App) {
    let gc_mode = match mode {
        ThemeMode::Dark => gpui_component::theme::ThemeMode::Dark,
        ThemeMode::Light => gpui_component::theme::ThemeMode::Light,
    };
    gpui_component::theme::Theme::change(gc_mode, window, cx);
}

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub bg_window: Hsla,
    pub bg_panel: Hsla,
    pub bg_header: Hsla,
    pub bg_header_active: Hsla,
    pub bg_row_alt: Hsla,
    pub bg_row_hover: Hsla,
    pub bg_row_selected: Hsla,
    pub bg_cursor_ring: Hsla,
    pub bg_tab_active: Hsla,
    pub bg_tab_inactive: Hsla,
    pub bg_button: Hsla,
    pub bg_button_hover: Hsla,
    pub bg_button_active: Hsla,
    pub bg_drop_highlight: Hsla,
    pub drop_copy_border: Hsla,
    pub drop_copy_bg: Hsla,
    pub drop_copy_badge_bg: Hsla,
    pub drop_move_border: Hsla,
    pub drop_move_bg: Hsla,
    pub drop_move_badge_bg: Hsla,
    pub badge_text: Hsla,
    pub border: Hsla,
    pub border_active: Hsla,
    pub text_primary: Hsla,
    pub text_secondary: Hsla,
    pub text_muted: Hsla,
    pub accent: Hsla,
    pub danger: Hsla,
    pub warning: Hsla,
    pub success: Hsla,
    pub folder_icon: Hsla,
    pub file_icon: Hsla,
}

impl Palette {
    pub fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self {
                bg_window: rgb(0x16181d).into(),
                bg_panel: rgb(0x1c1f26).into(),
                bg_header: rgb(0x232730).into(),
                bg_header_active: rgb(0x2a2f3a).into(),
                bg_row_alt: rgb(0x1f222a).into(),
                bg_row_hover: rgb(0x2a2f3a).into(),
                bg_row_selected: rgb(0x264166).into(),
                bg_cursor_ring: rgb(0x4c8dff).into(),
                bg_tab_active: rgb(0x1c1f26).into(),
                bg_tab_inactive: rgb(0x14171c).into(),
                bg_button: rgb(0x282d38).into(),
                bg_button_hover: rgb(0x343b49).into(),
                bg_button_active: rgb(0x3b4861).into(),
                bg_drop_highlight: rgb(0x1f4f3c).into(),
                drop_copy_border: rgb(0x3fb950).into(),
                drop_copy_bg: rgb(0x163826).into(),
                drop_copy_badge_bg: rgb(0x238636).into(),
                drop_move_border: rgb(0xf0883e).into(),
                drop_move_bg: rgb(0x3d2814).into(),
                drop_move_badge_bg: rgb(0xc66a18).into(),
                badge_text: rgb(0xffffff).into(),
                border: rgb(0x2d323e).into(),
                border_active: rgb(0x4c8dff).into(),
                text_primary: rgb(0xe6e9ef).into(),
                text_secondary: rgb(0xa7b0c0).into(),
                text_muted: rgb(0x6e7787).into(),
                accent: rgb(0x4c8dff).into(),
                danger: rgb(0xe05d6f).into(),
                warning: rgb(0xe3b341).into(),
                success: rgb(0x3fb950).into(),
                folder_icon: rgb(0xe8b34b).into(),
                file_icon: rgb(0x8b949e).into(),
            },
            ThemeMode::Light => Self {
                bg_window: rgb(0xf1f3f6).into(),
                bg_panel: rgb(0xffffff).into(),
                bg_header: rgb(0xe9ecf2).into(),
                bg_header_active: rgb(0xdde3ee).into(),
                bg_row_alt: rgb(0xf7f8fa).into(),
                bg_row_hover: rgb(0xeef2f8).into(),
                bg_row_selected: rgb(0xd4e5ff).into(),
                bg_cursor_ring: rgb(0x2563eb).into(),
                bg_tab_active: rgb(0xffffff).into(),
                bg_tab_inactive: rgb(0xe2e6ee).into(),
                bg_button: rgb(0xe4e8f0).into(),
                bg_button_hover: rgb(0xd4dae6).into(),
                bg_button_active: rgb(0xc4d3f5).into(),
                bg_drop_highlight: rgb(0xcdf5dd).into(),
                drop_copy_border: rgb(0x16a34a).into(),
                drop_copy_bg: rgb(0xdcfce7).into(),
                drop_copy_badge_bg: rgb(0x16a34a).into(),
                drop_move_border: rgb(0xd97706).into(),
                drop_move_bg: rgb(0xfef3c7).into(),
                drop_move_badge_bg: rgb(0xd97706).into(),
                badge_text: rgb(0xffffff).into(),
                border: rgb(0xd0d7e2).into(),
                border_active: rgb(0x2563eb).into(),
                text_primary: rgb(0x1e2430).into(),
                text_secondary: rgb(0x4b5563).into(),
                text_muted: rgb(0x8892a2).into(),
                accent: rgb(0x2563eb).into(),
                danger: rgb(0xc93b4b).into(),
                warning: rgb(0xb47b00).into(),
                success: rgb(0x1a7f37).into(),
                folder_icon: rgb(0xd98a1c).into(),
                file_icon: rgb(0x64748b).into(),
            },
        }
    }
}

pub fn tab_color_hsla(color: TabColor) -> Option<Hsla> {
    match color {
        TabColor::None => None,
        TabColor::Blue => Some(rgb(0x4c8dff).into()),
        TabColor::Green => Some(rgb(0x3fb950).into()),
        TabColor::Amber => Some(rgb(0xe3b341).into()),
        TabColor::Red => Some(rgb(0xe05d6f).into()),
        TabColor::Purple => Some(rgb(0xa371f7).into()),
        TabColor::Teal => Some(rgb(0x39c5cf).into()),
    }
}
