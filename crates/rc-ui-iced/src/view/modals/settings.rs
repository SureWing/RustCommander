use iced::widget::{button, checkbox, column, row, rule, slider, space, text, text_input};
use iced::{Alignment, Element};
use rc_core::{
    t, ExtensionColumnMode, HitTestMode, Locale, SplitLayout, TabWidthMode, TextKey, ThemeMode,
    WindowStartMode,
};

use crate::app::App;
use crate::message::Message;
use crate::state::{SettingsDraft, UiAction};
use crate::theme::{self, Palette};

pub fn view<'a>(app: &App, draft: &SettingsDraft) -> Element<'a, Message> {
    let locale = app.state.locale();
    let cfg = &app.state.config;
    let pal = Palette::for_mode(cfg.theme);

    let tab_btn = |label: &'static str, idx: usize| {
        button(text(label).size(12))
            .padding([5, 12])
            .style(if draft.active_tab == idx {
                theme::primary_button
            } else {
                theme::flat_button
            })
            .on_press(Message::Action(UiAction::SetSettingsTab(idx)))
    };

    let choice = |label: &'static str, active: bool, action: UiAction| {
        button(text(label).size(11))
            .padding([4, 9])
            .style(if active {
                theme::primary_button
            } else {
                theme::flat_button
            })
            .on_press(Message::Action(action))
    };

    let body: Element<'a, Message> = match draft.active_tab {
        0 => column![
            row![
                text(t(locale, TextKey::SettingsTheme)).size(12).width(140),
                choice(
                    t(locale, TextKey::SettingsThemeDark),
                    cfg.theme == ThemeMode::Dark,
                    UiAction::SetSettingsTheme(ThemeMode::Dark),
                ),
                choice(
                    t(locale, TextKey::SettingsThemeLight),
                    cfg.theme == ThemeMode::Light,
                    UiAction::SetSettingsTheme(ThemeMode::Light),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsLanguage))
                    .size(12)
                    .width(140),
                choice(
                    "中文",
                    cfg.locale == Locale::ZhCn,
                    UiAction::SetSettingsLocale(Locale::ZhCn),
                ),
                choice(
                    "English",
                    cfg.locale == Locale::EnUs,
                    UiAction::SetSettingsLocale(Locale::EnUs),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsUiFont)).size(12).width(140),
                text_input("", &draft.ui_font)
                    .size(12)
                    .padding([4, 8])
                    .on_input(|s| Message::Action(UiAction::SetSettingsUiFont(s))),
                text(if locale == Locale::ZhCn {
                    "(重启生效)"
                } else {
                    "(restart)"
                })
                .size(10)
                .color(pal.text_muted),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsUiFontSize))
                    .size(12)
                    .width(140),
                slider(10.0..=20.0, cfg.ui_font_size, |v| {
                    Message::Action(UiAction::SetSettingsUiFontSize(v))
                })
                .width(180),
                text(format!("{:.0} px", cfg.ui_font_size)).size(12),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsListFont))
                    .size(12)
                    .width(140),
                text_input("", &draft.list_font)
                    .size(12)
                    .padding([4, 8])
                    .on_input(|s| Message::Action(UiAction::SetSettingsListFont(s))),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsListFontSize))
                    .size(12)
                    .width(140),
                slider(10.0..=24.0, cfg.list_font_size, |v| {
                    Message::Action(UiAction::SetSettingsListFontSize(v))
                })
                .width(180),
                text(format!("{:.0} px", cfg.list_font_size)).size(12),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsRowHeight))
                    .size(12)
                    .width(140),
                slider(18.0..=48.0, cfg.row_height, |v| {
                    Message::Action(UiAction::SetSettingsRowHeight(v))
                })
                .width(180),
                text(format!("{:.0} px", cfg.row_height)).size(12),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        ]
        .spacing(10)
        .into(),
        1 => column![
            row![
                text(t(locale, TextKey::SettingsSplitMode))
                    .size(12)
                    .width(140),
                choice(
                    t(locale, TextKey::SettingsSplitVert),
                    cfg.split_layout == SplitLayout::Vertical,
                    UiAction::SetSettingsSplitLayout(SplitLayout::Vertical),
                ),
                choice(
                    t(locale, TextKey::SettingsSplitHoriz),
                    cfg.split_layout == SplitLayout::Horizontal,
                    UiAction::SetSettingsSplitLayout(SplitLayout::Horizontal),
                ),
                choice(
                    t(locale, TextKey::SettingsSplitSingle),
                    cfg.split_layout == SplitLayout::Single,
                    UiAction::SetSettingsSplitLayout(SplitLayout::Single),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsHitMode))
                    .size(12)
                    .width(140),
                choice(
                    t(locale, TextKey::SettingsHitFullRow),
                    cfg.hit_test_mode == HitTestMode::FullRow,
                    UiAction::SetSettingsHitTestMode(HitTestMode::FullRow),
                ),
                choice(
                    t(locale, TextKey::SettingsHitNameOnly),
                    cfg.hit_test_mode == HitTestMode::NameOnly,
                    UiAction::SetSettingsHitTestMode(HitTestMode::NameOnly),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsExtMode))
                    .size(12)
                    .width(140),
                choice(
                    t(locale, TextKey::SettingsExtSeparate),
                    cfg.ext_column_mode == ExtensionColumnMode::Separate,
                    UiAction::SetSettingsExtMode(ExtensionColumnMode::Separate),
                ),
                choice(
                    t(locale, TextKey::SettingsExtCombined),
                    cfg.ext_column_mode == ExtensionColumnMode::Combined,
                    UiAction::SetSettingsExtMode(ExtensionColumnMode::Combined),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsTabWidthMode))
                    .size(12)
                    .width(140),
                choice(
                    t(locale, TextKey::SettingsTabWidthAutoFill),
                    cfg.tab_width_mode == TabWidthMode::AutoFill,
                    UiAction::SetSettingsTabWidthMode(TabWidthMode::AutoFill),
                ),
                choice(
                    t(locale, TextKey::SettingsTabWidthFixed),
                    cfg.tab_width_mode == TabWidthMode::Fixed,
                    UiAction::SetSettingsTabWidthMode(TabWidthMode::Fixed),
                ),
                choice(
                    t(locale, TextKey::SettingsTabWidthCompact),
                    cfg.tab_width_mode == TabWidthMode::Compact,
                    UiAction::SetSettingsTabWidthMode(TabWidthMode::Compact),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            row![
                text(t(locale, TextKey::SettingsWindowStart))
                    .size(12)
                    .width(140),
                choice(
                    t(locale, TextKey::SettingsWindowRemember),
                    cfg.window_start_mode == WindowStartMode::RememberLast,
                    UiAction::SetSettingsWindowStartMode(WindowStartMode::RememberLast),
                ),
                choice(
                    t(locale, TextKey::SettingsWindowAlwaysMax),
                    cfg.window_start_mode == WindowStartMode::AlwaysMaximized,
                    UiAction::SetSettingsWindowStartMode(WindowStartMode::AlwaysMaximized),
                ),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
            checkbox(cfg.show_hidden)
                .label(t(locale, TextKey::SettingsShowHidden))
                .on_toggle(|v| Message::Action(UiAction::SetSettingsShowHidden(v))),
            checkbox(cfg.dirs_first)
                .label(t(locale, TextKey::SettingsDirsFirst))
                .on_toggle(|v| Message::Action(UiAction::SetSettingsDirsFirst(v))),
            checkbox(cfg.show_sidebar)
                .label(t(locale, TextKey::SettingsShowSidebar))
                .on_toggle(|v| Message::Action(UiAction::SetSettingsShowSidebar(v))),
            checkbox(cfg.confirm_trash_delete)
                .label(t(locale, TextKey::SettingsConfirmTrashDelete))
                .on_toggle(|v| Message::Action(UiAction::SetSettingsConfirmTrashDelete(v))),
            row![
                text(t(locale, TextKey::SettingsTabFixedWidth))
                    .size(12)
                    .width(140),
                slider(90.0..=320.0, cfg.tab_fixed_width, |v| {
                    Message::Action(UiAction::SetSettingsTabFixedWidth(v))
                })
                .width(180),
                text(format!("{:.0} px", cfg.tab_fixed_width)).size(12),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
            checkbox(cfg.tab_multi_row)
                .label(t(locale, TextKey::SettingsTabMultiRow))
                .on_toggle(|v| Message::Action(UiAction::SetSettingsTabMultiRow(v))),
            checkbox(cfg.use_native_icons)
                .label(t(locale, TextKey::SettingsUseNativeIcons))
                .on_toggle(|v| Message::Action(UiAction::SetSettingsUseNativeIcons(v))),
        ]
        .spacing(8)
        .into(),
        _ => {
            let mut tools = column![].spacing(10);
            if cfg!(windows) {
                tools = tools.push(
                    row![
                        text(t(locale, TextKey::SettingsEverythingInstance))
                            .size(12)
                            .width(150),
                        text_input("default", &draft.everything_instance)
                            .size(12)
                            .padding([4, 8])
                            .on_input(|s| {
                                Message::Action(UiAction::SetSettingsEverythingInstance(s))
                            }),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                );
            } else {
                let index_note = if cfg!(target_os = "macos") {
                    if locale == Locale::ZhCn {
                        "快速搜索索引：自动使用 macOS Spotlight (mdfind)，无需额外安装工具。"
                    } else {
                        "Search index: uses native macOS Spotlight (mdfind) automatically."
                    }
                } else if locale == Locale::ZhCn {
                    "快速搜索索引：检测到 plocate / locate 时自动启用，否则回退内置多线程搜索。"
                } else {
                    "Search index: uses plocate / locate when available, else built-in scanner."
                };
                tools = tools.push(text(index_note).size(11).color(pal.text_secondary));
            }
            tools
                .push(
                    row![
                        text(t(locale, TextKey::SettingsCustomTerminal))
                            .size(12)
                            .width(150),
                        text_input("auto", &draft.custom_terminal)
                            .size(12)
                            .padding([4, 8])
                            .on_input(|s| Message::Action(UiAction::SetSettingsCustomTerminal(s))),
                    ]
                    .spacing(6)
                    .align_y(Alignment::Center),
                )
                .push(rule::horizontal(1))
                .push(
                    row![
                        text(format!(
                            "{}: {}",
                            t(locale, TextKey::SettingsDefaultFmTitle),
                            if app.state.default_fm_active {
                                t(locale, TextKey::SettingsDefaultFmActive)
                            } else {
                                t(locale, TextKey::SettingsDefaultFmInactive)
                            }
                        ))
                        .size(12)
                        .color(pal.text_secondary),
                        space::horizontal(),
                        button(text(t(locale, TextKey::SettingsDefaultFmEnable)).size(12))
                            .padding([4, 10])
                            .style(theme::flat_button)
                            .on_press(Message::Action(UiAction::EnableDefaultFm)),
                        button(text(t(locale, TextKey::SettingsDefaultFmRestore)).size(12))
                            .padding([4, 10])
                            .style(theme::flat_button)
                            .on_press(Message::Action(UiAction::RestoreDefaultFm)),
                    ]
                    .spacing(8)
                    .align_y(Alignment::Center),
                )
                .push(
                    text(format!(
                        "{}: {} ({})",
                        if locale == Locale::ZhCn {
                            "渲染器"
                        } else {
                            "Renderer"
                        },
                        app.renderer_info.as_deref().unwrap_or("detecting..."),
                        if cfg!(debug_assertions) {
                            "debug"
                        } else {
                            "release"
                        }
                    ))
                    .size(11)
                    .color(pal.text_muted),
                )
                .into()
        }
    };

    column![
        text(t(locale, TextKey::SettingsTitle)).size(16),
        row![
            tab_btn(t(locale, TextKey::SettingsTabFonts), 0),
            tab_btn(t(locale, TextKey::SettingsTabBehavior), 1),
            tab_btn(t(locale, TextKey::SettingsTabTools), 2),
        ]
        .spacing(6),
        rule::horizontal(1),
        body,
        rule::horizontal(1),
        row![
            button(text(t(locale, TextKey::SettingsResetDefaults)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::ResetSettingsDefaults)),
            space::horizontal(),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::SettingsCancel)),
            button(text(t(locale, TextKey::SettingsSaveClose)).size(12))
                .padding([5, 14])
                .style(theme::primary_button)
                .on_press(Message::Action(UiAction::SettingsSave)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .into()
}
