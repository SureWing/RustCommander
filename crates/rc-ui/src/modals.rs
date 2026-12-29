use gpui::{
    div, prelude::*, px, uniform_list, ClipboardItem, Context, MouseButton, SharedString, Window,
};
use gpui_component::input::Input;
use gpui_component::Icon;
use rc_core::{
    t, AppConfig, ConflictChoice, ConflictDecision, ExtensionColumnMode, HitTestMode, Locale,
    PaneId, SplitLayout, TabCloseResult, TabColor, TabLockMode, TextKey, ThemeMode, TransferKind,
};
use rc_platform::{open_default, open_terminal_at, reveal_in_system_explorer, ClipboardOp};
use rc_vfs::{LocalFs, VfsPath};

use crate::pane_view::{entry_icon_name, format_modified, format_size};
use crate::theme::{sync_component_theme, tab_color_hsla, Palette};
use crate::workspace_view::{menu_item, ActiveModal, RustCommanderWorkspace};

fn pill_btn(
    id: SharedString,
    label: impl Into<SharedString>,
    active: bool,
    ui_fs: f32,
    pal: Palette,
    handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(4.0))
        .bg(if active {
            pal.bg_button_active
        } else {
            pal.bg_button
        })
        .hover(|s| s.bg(pal.bg_button_hover))
        .cursor_pointer()
        .text_size(px(ui_fs))
        .text_color(pal.text_primary)
        .child(label.into())
        .on_mouse_down(MouseButton::Left, handler)
}

impl RustCommanderWorkspace {
    pub(crate) fn render_modal(
        &mut self,
        window: &Window,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let locale = self.config.locale;
        let ui_fs = self.config.ui_font_size;
        let list_fs = self.config.list_font_size;
        match self.modal.clone() {
            ActiveModal::None => None,
            ActiveModal::Conflict {
                info,
                respond,
                apply_to_all,
            } => {
                let make_btn =
                    |label: &'static str, choice: ConflictChoice, cx: &mut Context<Self>| {
                        let r = respond.clone();
                        div()
                            .id(SharedString::from(format!("cf-{choice:?}")))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(4.0))
                            .bg(pal.bg_button)
                            .hover(|s| s.bg(pal.bg_button_hover))
                            .cursor_pointer()
                            .text_size(px(ui_fs))
                            .text_color(pal.text_primary)
                            .child(label)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _ev, window, cx| {
                                    let _ = r.send(ConflictDecision {
                                        choice,
                                        apply_to_all,
                                    });
                                    this.close_modal(window, cx);
                                    cx.notify();
                                }),
                            )
                    };
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.5))
                        .child(
                            div()
                                .w(px(520.0))
                                .p(px(16.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs + 2.0))
                                        .text_color(pal.text_primary)
                                        .child(t(locale, TextKey::ConflictTitle)),
                                )
                                .child(
                                    div()
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(SharedString::from(format!(
                                            "{} ({}, {})\n-> {} ({}, {})",
                                            info.source.display(),
                                            format_size(info.src_size),
                                            format_modified(info.src_modified),
                                            info.destination.display(),
                                            format_size(info.dst_size),
                                            format_modified(info.dst_modified),
                                        ))),
                                )
                                .child(
                                    div()
                                        .id("cf-all")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_primary)
                                        .child(if apply_to_all { "[x]" } else { "[ ]" })
                                        .child(t(locale, TextKey::ApplyToAll))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Conflict {
                                                    apply_to_all, ..
                                                } = &mut this.modal
                                                {
                                                    *apply_to_all = !*apply_to_all;
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(6.0))
                                        .child(make_btn(
                                            t(locale, TextKey::Overwrite),
                                            ConflictChoice::Overwrite,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::Skip),
                                            ConflictChoice::Skip,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::AutoRename),
                                            ConflictChoice::AutoRename,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::OverwriteIfNewer),
                                            ConflictChoice::OverwriteIfNewer,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::Cancel),
                                            ConflictChoice::Cancel,
                                            cx,
                                        )),
                                ),
                        ),
                )
            }
            ActiveModal::Rename { .. }
            | ActiveModal::NewItem { .. }
            | ActiveModal::AddressBar { .. } => {
                let title_key = match &self.modal {
                    ActiveModal::Rename { .. } => TextKey::RenameTitle,
                    ActiveModal::NewItem { is_dir: true, .. } => TextKey::NewFolderTitle,
                    ActiveModal::NewItem { is_dir: false, .. } => TextKey::NewFileTitle,
                    _ => TextKey::AddressBarTitle,
                };
                let input = self.modal_text_input.clone();
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                        .child(
                            div()
                                .w(px(460.0))
                                .p(px(14.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs + 1.0))
                                        .text_color(pal.text_primary)
                                        .child(t(locale, title_key)),
                                )
                                .child(Input::new(&input).cleanable(true))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(pill_btn(
                                            "mdl-ok".into(),
                                            t(locale, TextKey::Confirm),
                                            true,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, window, cx| {
                                                this.submit_modal(window, cx);
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "mdl-cancel".into(),
                                            t(locale, TextKey::Cancel),
                                            false,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, window, cx| {
                                                this.close_modal(window, cx);
                                                cx.notify();
                                            }),
                                        )),
                                ),
                        ),
                )
            }
            ActiveModal::TabAlias { color, .. } => {
                let colors = [
                    TabColor::None,
                    TabColor::Blue,
                    TabColor::Green,
                    TabColor::Amber,
                    TabColor::Red,
                    TabColor::Purple,
                    TabColor::Teal,
                ];
                let input = self.modal_text_input.clone();
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                        .child(
                            div()
                                .w(px(390.0))
                                .p(px(14.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs + 1.0))
                                        .text_color(pal.text_primary)
                                        .child(t(locale, TextKey::TabAliasTitle)),
                                )
                                .child(Input::new(&input).cleanable(true))
                                .child(div().flex().flex_row().gap(px(8.0)).children(
                                    colors.into_iter().map(|c| {
                                        let is_sel = c == color;
                                        let sw = tab_color_hsla(c).unwrap_or(pal.text_muted);
                                        div()
                                            .id(SharedString::from(format!("tc-{c:?}")))
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded_full()
                                            .bg(sw)
                                            .when(is_sel, |d| {
                                                d.border_2().border_color(pal.text_primary)
                                            })
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _ev, _w, cx| {
                                                    if let ActiveModal::TabAlias {
                                                        color: cur,
                                                        ..
                                                    } = &mut this.modal
                                                    {
                                                        *cur = c;
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                    }),
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(pill_btn(
                                            "ta-ok".into(),
                                            t(locale, TextKey::Confirm),
                                            true,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, window, cx| {
                                                this.submit_modal(window, cx);
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "ta-cancel".into(),
                                            t(locale, TextKey::Cancel),
                                            false,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, window, cx| {
                                                this.close_modal(window, cx);
                                                cx.notify();
                                            }),
                                        )),
                                ),
                        ),
                )
            }
            ActiveModal::Settings { active_tab } => {
                let ui_f_in = self.settings_ui_font_input.clone();
                let list_f_in = self.settings_list_font_input.clone();
                let ev_in = self.settings_everything_input.clone();
                let term_in = self.settings_terminal_input.clone();

                let ui_presets = [
                    "Microsoft YaHei UI",
                    "Segoe UI",
                    "PingFang SC",
                    "Noto Sans CJK SC",
                ];
                let list_presets = [
                    "Microsoft YaHei UI",
                    "Consolas",
                    "JetBrains Mono",
                    "Segoe UI",
                ];

                let content = match active_tab {
                    0 => div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(120.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsTheme)),
                                )
                                .child(pill_btn(
                                    "st-dark".into(),
                                    t(locale, TextKey::SettingsThemeDark),
                                    self.config.theme == ThemeMode::Dark,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, window, cx| {
                                        this.config.theme = ThemeMode::Dark;
                                        sync_component_theme(ThemeMode::Dark, Some(window), cx);
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-light".into(),
                                    t(locale, TextKey::SettingsThemeLight),
                                    self.config.theme == ThemeMode::Light,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, window, cx| {
                                        this.config.theme = ThemeMode::Light;
                                        sync_component_theme(ThemeMode::Light, Some(window), cx);
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(120.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsLanguage)),
                                )
                                .child(pill_btn(
                                    "st-zh".into(),
                                    "简体中文",
                                    self.config.locale == Locale::ZhCn,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.locale = Locale::ZhCn;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-en".into(),
                                    "English",
                                    self.config.locale == Locale::EnUs,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.locale = Locale::EnUs;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsUiFont)),
                                )
                                .child(div().flex().flex_row().gap(px(4.0)).children(
                                    ui_presets.into_iter().enumerate().map(|(i, f)| {
                                        pill_btn(
                                            SharedString::from(format!("st-uif-{i}")),
                                            f,
                                            self.config.ui_font_family == f,
                                            ui_fs - 0.5,
                                            pal,
                                            cx.listener(move |this, _ev, window, cx| {
                                                this.config.ui_font_family = f.to_string();
                                                this.settings_ui_font_input
                                                    .update(cx, |s, cx| s.set_value(f, window, cx));
                                                this.persist_state();
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ))
                                .child(Input::new(&ui_f_in)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(120.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsUiFontSize)),
                                )
                                .child(pill_btn(
                                    "st-uis-dec".into(),
                                    "-",
                                    false,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.ui_font_size -= 1.0;
                                        this.config.clamp_metrics();
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .w(px(42.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_primary)
                                        .child(format!("{:.0}px", self.config.ui_font_size)),
                                )
                                .child(pill_btn(
                                    "st-uis-inc".into(),
                                    "+",
                                    false,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.ui_font_size += 1.0;
                                        this.config.clamp_metrics();
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsListFont)),
                                )
                                .child(div().flex().flex_row().gap(px(4.0)).children(
                                    list_presets.into_iter().enumerate().map(|(i, f)| {
                                        pill_btn(
                                            SharedString::from(format!("st-lf-{i}")),
                                            f,
                                            self.config.list_font_family == f,
                                            ui_fs - 0.5,
                                            pal,
                                            cx.listener(move |this, _ev, window, cx| {
                                                this.config.list_font_family = f.to_string();
                                                this.settings_list_font_input
                                                    .update(cx, |s, cx| s.set_value(f, window, cx));
                                                this.persist_state();
                                                cx.notify();
                                            }),
                                        )
                                    }),
                                ))
                                .child(Input::new(&list_f_in)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(120.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsListFontSize)),
                                )
                                .child(pill_btn(
                                    "st-ls-dec".into(),
                                    "-",
                                    false,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.list_font_size -= 1.0;
                                        this.config.clamp_metrics();
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .w(px(42.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_primary)
                                        .child(format!("{:.0}px", self.config.list_font_size)),
                                )
                                .child(pill_btn(
                                    "st-ls-inc".into(),
                                    "+",
                                    false,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.list_font_size += 1.0;
                                        this.config.clamp_metrics();
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .ml(px(16.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsRowHeight)),
                                )
                                .child(pill_btn(
                                    "st-rh-dec".into(),
                                    "-",
                                    false,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.row_height -= 2.0;
                                        this.config.clamp_metrics();
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(
                                    div()
                                        .w(px(42.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_primary)
                                        .child(format!("{:.0}px", self.config.row_height)),
                                )
                                .child(pill_btn(
                                    "st-rh-inc".into(),
                                    "+",
                                    false,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.row_height += 2.0;
                                        this.config.clamp_metrics();
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        ),
                    1 => div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(130.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsSplitMode)),
                                )
                                .child(pill_btn(
                                    "st-sp-v".into(),
                                    t(locale, TextKey::SettingsSplitVert),
                                    self.model.split == SplitLayout::Vertical,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.model.split = SplitLayout::Vertical;
                                        this.config.split_layout = SplitLayout::Vertical;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-sp-h".into(),
                                    t(locale, TextKey::SettingsSplitHoriz),
                                    self.model.split == SplitLayout::Horizontal,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.model.split = SplitLayout::Horizontal;
                                        this.config.split_layout = SplitLayout::Horizontal;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-sp-s".into(),
                                    t(locale, TextKey::SettingsSplitSingle),
                                    self.model.split == SplitLayout::Single,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.model.split = SplitLayout::Single;
                                        this.config.split_layout = SplitLayout::Single;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsHitMode)),
                                )
                                .child(pill_btn(
                                    "st-hit-n".into(),
                                    t(locale, TextKey::SettingsHitNameOnly),
                                    self.config.hit_test_mode == HitTestMode::NameOnly,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.hit_test_mode = HitTestMode::NameOnly;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-hit-f".into(),
                                    t(locale, TextKey::SettingsHitFullRow),
                                    self.config.hit_test_mode == HitTestMode::FullRow,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.hit_test_mode = HitTestMode::FullRow;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .w(px(130.0))
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsExtMode)),
                                )
                                .child(pill_btn(
                                    "st-ext-s".into(),
                                    t(locale, TextKey::SettingsExtSeparate),
                                    self.config.ext_column_mode == ExtensionColumnMode::Separate,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.ext_column_mode = ExtensionColumnMode::Separate;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-ext-c".into(),
                                    t(locale, TextKey::SettingsExtCombined),
                                    self.config.ext_column_mode == ExtensionColumnMode::Combined,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.ext_column_mode = ExtensionColumnMode::Combined;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .gap(px(8.0))
                                .child(pill_btn(
                                    "st-hid".into(),
                                    format!(
                                        "{} {}",
                                        if self.config.show_hidden {
                                            "[x]"
                                        } else {
                                            "[ ]"
                                        },
                                        t(locale, TextKey::SettingsShowHidden)
                                    ),
                                    self.config.show_hidden,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        let v = !this.config.show_hidden;
                                        this.config.show_hidden = v;
                                        this.model.left.show_hidden = v;
                                        this.model.right.show_hidden = v;
                                        this.reload_pane(PaneId::Left);
                                        this.reload_pane(PaneId::Right);
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-df".into(),
                                    format!(
                                        "{} {}",
                                        if self.config.dirs_first { "[x]" } else { "[ ]" },
                                        t(locale, TextKey::SettingsDirsFirst)
                                    ),
                                    self.config.dirs_first,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        let v = !this.config.dirs_first;
                                        this.config.dirs_first = v;
                                        let mut ls = this.model.left.sort_spec;
                                        ls.dirs_first = v;
                                        this.model.left.resort(ls);
                                        let mut rs = this.model.right.sort_spec;
                                        rs.dirs_first = v;
                                        this.model.right.resort(rs);
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                ))
                                .child(pill_btn(
                                    "st-sb".into(),
                                    format!(
                                        "{} {}",
                                        if self.config.show_sidebar {
                                            "[x]"
                                        } else {
                                            "[ ]"
                                        },
                                        t(locale, TextKey::SettingsShowSidebar)
                                    ),
                                    self.config.show_sidebar,
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.config.show_sidebar = !this.config.show_sidebar;
                                        this.persist_state();
                                        cx.notify();
                                    }),
                                )),
                        ),
                    _ => div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsEverythingInstance)),
                                )
                                .child(Input::new(&ev_in).cleanable(true)),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SettingsCustomTerminal)),
                                )
                                .child(Input::new(&term_in).cleanable(true)),
                        ),
                };

                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                        .child(
                            div()
                                .w(px(620.0))
                                .p(px(16.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(12.0))
                                .child(
                                    div()
                                        .text_size(px(ui_fs + 3.0))
                                        .text_color(pal.text_primary)
                                        .child(t(locale, TextKey::SettingsTitle)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(6.0))
                                        .border_b_1()
                                        .border_color(pal.border)
                                        .pb(px(8.0))
                                        .child(pill_btn(
                                            "st-tab-0".into(),
                                            t(locale, TextKey::SettingsTabFonts),
                                            active_tab == 0,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Settings { active_tab } =
                                                    &mut this.modal
                                                {
                                                    *active_tab = 0;
                                                }
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "st-tab-1".into(),
                                            t(locale, TextKey::SettingsTabBehavior),
                                            active_tab == 1,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Settings { active_tab } =
                                                    &mut this.modal
                                                {
                                                    *active_tab = 1;
                                                }
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "st-tab-2".into(),
                                            t(locale, TextKey::SettingsTabTools),
                                            active_tab == 2,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Settings { active_tab } =
                                                    &mut this.modal
                                                {
                                                    *active_tab = 2;
                                                }
                                                cx.notify();
                                            }),
                                        )),
                                )
                                .child(content)
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_between()
                                        .pt(px(8.0))
                                        .border_t_1()
                                        .border_color(pal.border)
                                        .child(pill_btn(
                                            "st-reset".into(),
                                            t(locale, TextKey::SettingsResetDefaults),
                                            false,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, window, cx| {
                                                this.config = AppConfig::default();
                                                sync_component_theme(
                                                    this.config.theme,
                                                    Some(window),
                                                    cx,
                                                );
                                                let uf = this.config.ui_font_family.clone();
                                                let lf = this.config.list_font_family.clone();
                                                this.settings_ui_font_input.update(cx, |s, cx| {
                                                    s.set_value(uf, window, cx)
                                                });
                                                this.settings_list_font_input
                                                    .update(cx, |s, cx| {
                                                        s.set_value(lf, window, cx)
                                                    });
                                                this.settings_everything_input
                                                    .update(cx, |s, cx| {
                                                        s.set_value("", window, cx)
                                                    });
                                                this.settings_terminal_input.update(cx, |s, cx| {
                                                    s.set_value("", window, cx)
                                                });
                                                this.persist_state();
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "st-close".into(),
                                            t(locale, TextKey::SettingsSaveClose),
                                            true,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, window, cx| {
                                                this.persist_state();
                                                this.close_modal(window, cx);
                                                cx.notify();
                                            }),
                                        )),
                                ),
                        ),
                )
            }
            ActiveModal::ContextMenu {
                pane,
                target,
                tab_index,
                position,
            } => {
                let vp = window.viewport_size();
                let menu_w = 240.0_f32;
                let est_h = if target.is_some() {
                    280.0_f32
                } else {
                    170.0_f32
                };
                let x = f32::from(position.x)
                    .min((f32::from(vp.width) - menu_w - 8.0).max(8.0))
                    .max(8.0);
                let y = f32::from(position.y)
                    .min((f32::from(vp.height) - est_h - 8.0).max(8.0))
                    .max(8.0);
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _ev, window, cx| {
                                this.close_modal(window, cx);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(x))
                                .top(px(y))
                                .w(px(menu_w))
                                .p(px(6.0))
                                .rounded(px(6.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .when_some(tab_index, |d, t_idx| {
                                    let cur_alias = self
                                        .model
                                        .pane(pane)
                                        .tabs
                                        .tabs()
                                        .get(t_idx)
                                        .and_then(|t| t.alias.clone())
                                        .unwrap_or_default();
                                    let cur_color = self
                                        .model
                                        .pane(pane)
                                        .tabs
                                        .tabs()
                                        .get(t_idx)
                                        .map(|t| t.color)
                                        .unwrap_or(TabColor::None);
                                    d.child(menu_item(
                                        "ctx-lock",
                                        t(locale, TextKey::BtnLockTab),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            if let Some(id) = this
                                                .model
                                                .pane(pane)
                                                .tabs
                                                .tabs()
                                                .get(t_idx)
                                                .map(|t| t.id)
                                            {
                                                if let Some(tm) =
                                                    this.model.pane_mut(pane).tabs.tab_by_id_mut(id)
                                                {
                                                    tm.set_lock_mode(TabLockMode::Locked);
                                                    tm.color = TabColor::Amber;
                                                }
                                            }
                                            this.close_modal(window, cx);
                                            this.reload_pane(pane);
                                            this.sync_watched_dirs();
                                            this.persist_state();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-lock-allow",
                                        t(locale, TextKey::BtnLockAllowDir),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            if let Some(id) = this
                                                .model
                                                .pane(pane)
                                                .tabs
                                                .tabs()
                                                .get(t_idx)
                                                .map(|t| t.id)
                                            {
                                                if let Some(tm) =
                                                    this.model.pane_mut(pane).tabs.tab_by_id_mut(id)
                                                {
                                                    tm.set_lock_mode(
                                                        TabLockMode::LockedAllowDirChange,
                                                    );
                                                    tm.color = TabColor::Blue;
                                                }
                                            }
                                            this.close_modal(window, cx);
                                            this.reload_pane(pane);
                                            this.sync_watched_dirs();
                                            this.persist_state();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-unlock",
                                        t(locale, TextKey::BtnUnlockTab),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            if let Some(id) = this
                                                .model
                                                .pane(pane)
                                                .tabs
                                                .tabs()
                                                .get(t_idx)
                                                .map(|t| t.id)
                                            {
                                                if let Some(tm) =
                                                    this.model.pane_mut(pane).tabs.tab_by_id_mut(id)
                                                {
                                                    tm.set_lock_mode(TabLockMode::Unlocked);
                                                    tm.color = TabColor::None;
                                                }
                                            }
                                            this.close_modal(window, cx);
                                            this.persist_state();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-alias",
                                        t(locale, TextKey::BtnSetAlias),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            this.open_tab_alias_modal(
                                                pane,
                                                t_idx,
                                                cur_alias.clone(),
                                                cur_color,
                                                window,
                                                cx,
                                            );
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-close-tab",
                                        t(locale, TextKey::BtnCloseTab),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            if let TabCloseResult::Closed(_) =
                                                this.model.pane_mut(pane).tabs.close_tab(t_idx)
                                            {
                                                this.reload_pane(pane);
                                                this.persist_state();
                                            }
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                })
                                .when_some(target, |d, path| {
                                    let p_open = path.clone();
                                    let p_ren = path.clone();
                                    let p_copy = path.clone();
                                    let p_term = path.clone();
                                    let p_rev = path.clone();
                                    let p_sys = path.clone();
                                    d.child(menu_item(
                                        "ctx-open",
                                        t(locale, TextKey::BtnOpen),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            if p_open.is_dir() {
                                                this.navigate_pane(
                                                    pane,
                                                    VfsPath::Local(p_open.clone()),
                                                );
                                            } else {
                                                let _ = open_default(&p_open);
                                            }
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-clip-copy",
                                        t(locale, TextKey::BtnCopy),
                                        ui_fs,
                                        pal,
                                        cx.listener(|this, _ev, window, cx| {
                                            this.copy_or_cut_clipboard(ClipboardOp::Copy);
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-clip-cut",
                                        t(locale, TextKey::BtnCut),
                                        ui_fs,
                                        pal,
                                        cx.listener(|this, _ev, window, cx| {
                                            this.copy_or_cut_clipboard(ClipboardOp::Cut);
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-clip-paste",
                                        t(locale, TextKey::BtnPaste),
                                        ui_fs,
                                        pal,
                                        cx.listener(|this, _ev, window, cx| {
                                            this.paste_clipboard();
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-ren",
                                        t(locale, TextKey::BtnRename),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            if let Ok(entry) = LocalFs::stat_sync(&p_ren) {
                                                this.open_rename_modal(pane, &entry, window, cx);
                                            } else {
                                                this.close_modal(window, cx);
                                            }
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-del",
                                        t(locale, TextKey::BtnDelete),
                                        ui_fs,
                                        pal,
                                        cx.listener(|this, _ev, window, cx| {
                                            this.delete_selected(false);
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-copy-path",
                                        t(locale, TextKey::BtnCopyPath),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                p_copy.to_string_lossy().into_owned(),
                                            ));
                                            this.status_note = "Path copied".into();
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-term",
                                        t(locale, TextKey::BtnOpenTerminal),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            let dir = if p_term.is_dir() {
                                                p_term.as_path()
                                            } else {
                                                p_term.parent().unwrap_or(&p_term)
                                            };
                                            let _ = open_terminal_at(
                                                dir,
                                                this.config.custom_terminal.as_deref(),
                                            );
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-reveal",
                                        t(locale, TextKey::BtnSystemMenu),
                                        ui_fs,
                                        pal,
                                        cx.listener(move |this, _ev, window, cx| {
                                            let _ = reveal_in_system_explorer(&p_rev);
                                            #[cfg(windows)]
                                            {
                                                let _ = rc_platform::show_native_context_menu(
                                                    0,
                                                    &[p_sys.clone()],
                                                    0,
                                                    0,
                                                );
                                            }
                                            let _ = &p_sys;
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    ))
                                }),
                        ),
                )
            }
            ActiveModal::RightDragMenu {
                sources,
                target_dir,
            } => {
                let s1 = sources.clone();
                let d1 = target_dir.clone();
                let s2 = sources;
                let d2 = target_dir;
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.35))
                        .child(
                            div()
                                .w(px(220.0))
                                .p(px(8.0))
                                .rounded(px(6.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(menu_item(
                                    "rd-copy",
                                    t(locale, TextKey::BtnCopy),
                                    ui_fs,
                                    pal,
                                    cx.listener(move |this, _ev, window, cx| {
                                        this.start_transfer(
                                            TransferKind::Copy,
                                            s1.clone(),
                                            d1.clone(),
                                        );
                                        this.close_modal(window, cx);
                                        cx.notify();
                                    }),
                                ))
                                .child(menu_item(
                                    "rd-move",
                                    t(locale, TextKey::BtnMove),
                                    ui_fs,
                                    pal,
                                    cx.listener(move |this, _ev, window, cx| {
                                        this.start_transfer(
                                            TransferKind::Move,
                                            s2.clone(),
                                            d2.clone(),
                                        );
                                        this.close_modal(window, cx);
                                        cx.notify();
                                    }),
                                ))
                                .child(menu_item(
                                    "rd-cancel",
                                    t(locale, TextKey::Cancel),
                                    ui_fs,
                                    pal,
                                    cx.listener(|this, _ev, window, cx| {
                                        this.close_modal(window, cx);
                                        cx.notify();
                                    }),
                                )),
                        ),
                )
            }
            ActiveModal::Hotlist => Some(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::hsla(0.0, 0.0, 0.0, 0.35))
                    .child(
                        div()
                            .w(px(440.0))
                            .p(px(14.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_panel)
                            .border_1()
                            .border_color(pal.border)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(ui_fs + 2.0))
                                    .text_color(pal.text_primary)
                                    .child(t(locale, TextKey::BtnHotlist)),
                            )
                            .children(self.hotlist.items.iter().enumerate().map(|(i, item)| {
                                let p = item.path.clone();
                                div()
                                    .id(SharedString::from(format!("hl-{i}")))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .hover(|s| s.bg(pal.bg_row_hover))
                                    .cursor_pointer()
                                    .text_size(px(ui_fs))
                                    .text_color(pal.text_primary)
                                    .child(SharedString::from(format!(
                                        "{}  —  {}",
                                        item.title,
                                        p.display()
                                    )))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _ev, window, cx| {
                                            this.navigate_pane(
                                                this.model.active,
                                                VfsPath::Local(p.clone()),
                                            );
                                            this.close_modal(window, cx);
                                            cx.notify();
                                        }),
                                    )
                            }))
                            .child(menu_item(
                                "hl-add",
                                "+ Add current directory",
                                ui_fs,
                                pal,
                                cx.listener(|this, _ev, _w, cx| {
                                    if let Some(p) =
                                        this.model.active_pane().current_path().as_local()
                                    {
                                        let title =
                                            this.model.active_pane().current_path().display_name();
                                        this.hotlist.add(title, p.to_path_buf());
                                        this.persist_state();
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(menu_item(
                                "hl-close",
                                t(locale, TextKey::Cancel),
                                ui_fs,
                                pal,
                                cx.listener(|this, _ev, window, cx| {
                                    this.close_modal(window, cx);
                                    cx.notify();
                                }),
                            )),
                    ),
            ),
            ActiveModal::Search {
                hits,
                searching,
                scanned,
                matched,
                case_sensitive,
                use_regex,
                include_subdirs,
                used_everything,
                error,
            } => {
                let root_in = self.search_root_input.clone();
                let name_in = self.search_name_input.clone();
                let content_in = self.search_content_input.clone();
                let cur_dir_str = self
                    .model
                    .active_pane()
                    .current_path()
                    .as_local()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let drive_root_str = self
                    .model
                    .active_pane()
                    .current_path()
                    .as_local()
                    .and_then(|p| p.ancestors().last())
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_else(|| cur_dir_str.clone());

                let engine_badge = match used_everything {
                    Some(true) => t(locale, TextKey::SearchUsingEverything),
                    Some(false) => t(locale, TextKey::SearchUsingBuiltin),
                    None => "",
                };

                let hit_count = hits.len();
                let entity = cx.entity().clone();
                let hit_list = uniform_list("srch-hits", hit_count, move |range, _window, _cx| {
                    range
                        .map(|i| {
                            let hit = &hits[i];
                            let p = hit.entry.path.clone();
                            let p_open = hit.entry.path.clone();
                            let name = hit.entry.name.clone();
                            let is_dir = hit.entry.is_dir();
                            let ic = entry_icon_name(&hit.entry);
                            let ic_color = if is_dir {
                                pal.folder_icon
                            } else {
                                pal.file_icon
                            };
                            let ent = entity.clone();
                            let subtitle = if let Some(ln) = hit.matched_line {
                                let prev = hit.matched_preview.as_deref().unwrap_or("");
                                format!("{}  |  L{ln}: {prev}", p.display())
                            } else {
                                p.display().to_string()
                            };
                            div()
                                .id(SharedString::from(format!("srch-h-{i}")))
                                .flex()
                                .flex_col()
                                .w_full()
                                .h(px(40.0))
                                .px(px(8.0))
                                .py(px(3.0))
                                .bg(if i % 2 == 1 {
                                    pal.bg_row_alt
                                } else {
                                    pal.bg_panel
                                })
                                .hover(|s| s.bg(pal.bg_row_hover))
                                .cursor_pointer()
                                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                                    let p_c = p.clone();
                                    let po = p_open.clone();
                                    let nm = name.clone();
                                    ent.update(cx, |this, cx| {
                                        if ev.click_count >= 2 {
                                            if is_dir {
                                                this.navigate_pane(
                                                    this.model.active,
                                                    VfsPath::Local(po),
                                                );
                                            } else {
                                                let _ = open_default(&po);
                                            }
                                            this.close_modal(window, cx);
                                        } else if let Some(parent) = p_c.parent() {
                                            this.model.active_pane_mut().pending_cursor_name =
                                                Some(nm);
                                            this.navigate_pane(
                                                this.model.active,
                                                VfsPath::Local(parent.to_path_buf()),
                                            );
                                        }
                                        cx.notify();
                                    });
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .text_size(px(list_fs - 0.5))
                                        .text_color(pal.text_primary)
                                        .child(Icon::new(ic).size(px(14.0)).text_color(ic_color))
                                        .child(SharedString::from(hit.entry.name.clone())),
                                )
                                .child(
                                    div()
                                        .text_size(px((ui_fs - 1.5).max(10.0)))
                                        .text_color(pal.text_muted)
                                        .overflow_hidden()
                                        .child(SharedString::from(subtitle)),
                                )
                                .into_any_element()
                        })
                        .collect()
                })
                .flex_1()
                .w_full();

                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                        .child(
                            div()
                                .w(px(720.0))
                                .h(px(580.0))
                                .p(px(16.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(8.0))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_between()
                                        .items_center()
                                        .child(
                                            div()
                                                .text_size(px(ui_fs + 3.0))
                                                .text_color(pal.text_primary)
                                                .child(t(locale, TextKey::SearchTitle)),
                                        )
                                        .child(
                                            div()
                                                .text_size(px(ui_fs - 1.0))
                                                .text_color(pal.text_muted)
                                                .child(SharedString::from(format!(
                                                    "{engine_badge}  |  {matched} / {scanned}{}",
                                                    if searching { " ..." } else { "" }
                                                ))),
                                        ),
                                )
                                .child(
                                    div()
                                        .text_size(px(ui_fs - 1.0))
                                        .text_color(pal.text_secondary)
                                        .child(t(locale, TextKey::SearchHint)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .w(px(88.0))
                                                .text_size(px(ui_fs))
                                                .text_color(pal.text_secondary)
                                                .child(t(locale, TextKey::SearchScopeLabel)),
                                        )
                                        .child(div().flex_1().child(Input::new(&root_in)))
                                        .child(pill_btn(
                                            "srch-cur".into(),
                                            t(locale, TextKey::SearchScopeCurrent),
                                            false,
                                            ui_fs - 0.5,
                                            pal,
                                            cx.listener(move |this, _ev, window, cx| {
                                                let s = cur_dir_str.clone();
                                                this.search_root_input.update(cx, |st, cx| {
                                                    st.set_value(s, window, cx)
                                                });
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "srch-drv".into(),
                                            t(locale, TextKey::SearchScopeDrive),
                                            false,
                                            ui_fs - 0.5,
                                            pal,
                                            cx.listener(move |this, _ev, window, cx| {
                                                let s = drive_root_str.clone();
                                                this.search_root_input.update(cx, |st, cx| {
                                                    st.set_value(s, window, cx)
                                                });
                                                cx.notify();
                                            }),
                                        )),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .w(px(88.0))
                                                .text_size(px(ui_fs))
                                                .text_color(pal.text_secondary)
                                                .child(t(locale, TextKey::NameLabel)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .child(Input::new(&name_in).cleanable(true)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .child(
                                            div()
                                                .w(px(88.0))
                                                .text_size(px(ui_fs))
                                                .text_color(pal.text_secondary)
                                                .child(t(locale, TextKey::ContentLabel)),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .child(Input::new(&content_in).cleanable(true)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(8.0))
                                        .child(pill_btn(
                                            "srch-opt-cs".into(),
                                            format!(
                                                "{} {}",
                                                if case_sensitive { "[x]" } else { "[ ]" },
                                                t(locale, TextKey::SearchCaseSensitive)
                                            ),
                                            case_sensitive,
                                            ui_fs - 0.5,
                                            pal,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Search {
                                                    case_sensitive, ..
                                                } = &mut this.modal
                                                {
                                                    *case_sensitive = !*case_sensitive;
                                                }
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "srch-opt-rx".into(),
                                            format!(
                                                "{} {}",
                                                if use_regex { "[x]" } else { "[ ]" },
                                                t(locale, TextKey::SearchRegex)
                                            ),
                                            use_regex,
                                            ui_fs - 0.5,
                                            pal,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Search { use_regex, .. } =
                                                    &mut this.modal
                                                {
                                                    *use_regex = !*use_regex;
                                                }
                                                cx.notify();
                                            }),
                                        ))
                                        .child(pill_btn(
                                            "srch-opt-sub".into(),
                                            format!(
                                                "{} {}",
                                                if include_subdirs { "[x]" } else { "[ ]" },
                                                t(locale, TextKey::SearchIncludeSubdirs)
                                            ),
                                            include_subdirs,
                                            ui_fs - 0.5,
                                            pal,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Search {
                                                    include_subdirs, ..
                                                } = &mut this.modal
                                                {
                                                    *include_subdirs = !*include_subdirs;
                                                }
                                                cx.notify();
                                            }),
                                        )),
                                )
                                .when_some(error, |d, err| {
                                    d.child(
                                        div()
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(4.0))
                                            .bg(pal.danger)
                                            .text_size(px(ui_fs - 1.0))
                                            .text_color(pal.text_primary)
                                            .child(SharedString::from(err)),
                                    )
                                })
                                .child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .flex_1()
                                        .w_full()
                                        .rounded(px(4.0))
                                        .border_1()
                                        .border_color(pal.border)
                                        .overflow_hidden()
                                        .when(hit_count == 0, |d| {
                                            d.items_center().justify_center().child(
                                                div()
                                                    .text_size(px(ui_fs))
                                                    .text_color(pal.text_muted)
                                                    .child(t(locale, TextKey::SearchEmptyHint)),
                                            )
                                        })
                                        .when(hit_count > 0, |d| d.child(hit_list)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .justify_between()
                                        .child(
                                            div()
                                                .flex()
                                                .flex_row()
                                                .gap(px(6.0))
                                                .child(pill_btn(
                                                    "srch-run".into(),
                                                    t(locale, TextKey::SearchStart),
                                                    true,
                                                    ui_fs,
                                                    pal,
                                                    cx.listener(|this, _ev, _w, cx| {
                                                        this.start_search_from_inputs(cx);
                                                        cx.notify();
                                                    }),
                                                ))
                                                .when(searching, |d| {
                                                    d.child(pill_btn(
                                                        "srch-stop".into(),
                                                        t(locale, TextKey::SearchStop),
                                                        false,
                                                        ui_fs,
                                                        pal,
                                                        cx.listener(|this, _ev, _w, cx| {
                                                            this.stop_search();
                                                            cx.notify();
                                                        }),
                                                    ))
                                                })
                                                .child(pill_btn(
                                                    "srch-feed".into(),
                                                    t(locale, TextKey::FeedToListbox),
                                                    false,
                                                    ui_fs,
                                                    pal,
                                                    cx.listener(|this, _ev, window, cx| {
                                                        this.feed_search_to_panel(window, cx);
                                                        cx.notify();
                                                    }),
                                                )),
                                        )
                                        .child(pill_btn(
                                            "srch-close".into(),
                                            t(locale, TextKey::Cancel),
                                            false,
                                            ui_fs,
                                            pal,
                                            cx.listener(|this, _ev, window, cx| {
                                                this.stop_search();
                                                this.close_modal(window, cx);
                                                cx.notify();
                                            }),
                                        )),
                                ),
                        ),
                )
            }
        }
    }
}
