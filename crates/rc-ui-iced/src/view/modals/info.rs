use std::path::Path;

use iced::widget::{button, column, container, row, rule, scrollable, space, text};
use iced::{Element, Length};
use rc_core::{format_entry_attributes, format_entry_type, t, FolderSizeStats, TextKey};
use rc_vfs::FileEntry;

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme::{self, Palette};
use crate::view::file_list::format_size;

pub fn about<'a>(app: &App, active_tab: usize) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);

    let tab_btn = |label: &'static str, idx: usize| {
        button(text(label).size(12))
            .padding([5, 12])
            .style(if active_tab == idx {
                theme::primary_button
            } else {
                theme::flat_button
            })
            .on_press(Message::Action(UiAction::SetAboutTab(idx)))
    };

    let body: Element<'a, Message> = if active_tab == 0 {
        let mut info_col = column![
            text(t(locale, TextKey::AboutDesc)).size(12),
            text(format!(
                "{}: {} (iced 0.14)",
                t(locale, TextKey::AboutVersionLabel),
                env!("CARGO_PKG_VERSION")
            ))
            .size(12)
            .color(pal.text_secondary),
            text(format!(
                "{}: MIT OR Apache-2.0",
                t(locale, TextKey::AboutLicenseLabel)
            ))
            .size(12)
            .color(pal.text_secondary),
            text(format!(
                "Renderer: {}",
                app.renderer_info.as_deref().unwrap_or("detecting…")
            ))
            .size(11)
            .color(pal.text_muted),
        ]
        .spacing(10);
        if cfg!(windows) {
            info_col = info_col.push(
                container(
                    column![
                        text(t(locale, TextKey::AboutListaryTipTitle))
                            .size(12)
                            .color(pal.accent),
                        text(t(locale, TextKey::AboutListaryTipBody))
                            .size(11)
                            .color(pal.text_secondary),
                    ]
                    .spacing(4),
                )
                .padding(10)
                .width(Length::Fill)
                .style(theme::panel_box),
            );
        }
        info_col.into()
    } else {
        let mod_k = if cfg!(target_os = "macos") {
            "Cmd"
        } else {
            "Ctrl"
        };
        let del_k = if cfg!(target_os = "macos") {
            "Cmd+Backspace"
        } else {
            "Del"
        };
        let zh = locale == rc_core::Locale::ZhCn;
        let rows = [
            ("F2".to_string(), if zh { "重命名" } else { "Rename" }),
            (
                "F5 / F6".to_string(),
                if zh {
                    "复制 / 移动到对侧面板"
                } else {
                    "Copy / Move to opposite pane"
                },
            ),
            (
                "F7 / Shift+F4".to_string(),
                if zh {
                    "新建文件夹 / 新建文件"
                } else {
                    "New folder / New file"
                },
            ),
            (
                format!("{del_k} / Shift+{del_k}"),
                if zh {
                    if cfg!(target_os = "macos") {
                        "移到废纸篓 / 永久删除"
                    } else {
                        "移到回收站 / 永久删除"
                    }
                } else if cfg!(target_os = "macos") {
                    "Move to Trash / Permanent delete"
                } else {
                    "Trash / Permanent delete"
                },
            ),
            (
                format!("Tab / {mod_k}+U"),
                if zh {
                    "切换面板 / 互换左右面板"
                } else {
                    "Switch pane / Swap panes"
                },
            ),
            (
                "Backspace".to_string(),
                if zh {
                    "返回上级（或退格快速筛选）"
                } else {
                    "Go up (or pop quick filter)"
                },
            ),
            (
                if zh {
                    "双击空白处"
                } else {
                    "Double-click blank"
                }
                .to_string(),
                if zh {
                    "返回上级目录 (Directory Opus 风格)"
                } else {
                    "Go up (Directory Opus style)"
                },
            ),
            (
                format!("{mod_k}+T / {mod_k}+W / {mod_k}+Shift+T"),
                if zh {
                    "新建 / 关闭 / 恢复标签"
                } else {
                    "New / Close / Reopen tab"
                },
            ),
            (
                format!("{mod_k}+F / {mod_k}+Shift+F"),
                if zh {
                    "快速跳转 / 全局搜索"
                } else {
                    "QuickJump / Global search"
                },
            ),
            (
                format!("{mod_k}+D / {mod_k}+L / {mod_k}+H"),
                if zh {
                    "收藏夹 / 地址栏 / 隐藏文件"
                } else {
                    "Hotlist / Address bar / Hidden files"
                },
            ),
            (
                format!("{mod_k}+, / F1"),
                if zh {
                    "设置 / 快捷键"
                } else {
                    "Settings / Shortcuts"
                },
            ),
            (
                if cfg!(target_os = "macos") {
                    "Option+Shift+Enter"
                } else {
                    "Alt+Shift+Enter"
                }
                .to_string(),
                if zh {
                    "统计文件夹大小"
                } else {
                    "Calculate folder size"
                },
            ),
        ];
        let mut sc = column![].spacing(4);
        for (k, desc) in rows {
            sc = sc.push(
                row![
                    text(k).size(12).color(pal.accent).width(220),
                    text(desc).size(12).color(pal.text_secondary),
                ]
                .spacing(8),
            );
        }
        scrollable(sc).height(260).into()
    };

    column![
        text(t(locale, TextKey::AboutTitle)).size(16),
        row![
            tab_btn(t(locale, TextKey::AboutTabInfo), 0),
            tab_btn(t(locale, TextKey::AboutTabShortcuts), 1),
        ]
        .spacing(6),
        rule::horizontal(1),
        body,
        rule::horizontal(1),
        row![
            space::horizontal(),
            button(text(t(locale, TextKey::AboutClose)).size(12))
                .padding([5, 14])
                .style(theme::primary_button)
                .on_press(Message::Action(UiAction::CloseModal)),
        ],
    ]
    .spacing(12)
    .into()
}

pub fn properties<'a>(
    app: &App,
    path: &Path,
    entry: &FileEntry,
    folder_size: Option<u64>,
    measuring: bool,
) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);

    let size_txt = if entry.is_dir() {
        if let Some(b) = folder_size {
            format!("{} ({b} B)", format_size(b))
        } else if measuring {
            t(locale, TextKey::StatusMeasuringFolders).to_string()
        } else {
            "<DIR>".into()
        }
    } else {
        format!("{} ({} B)", format_size(entry.size), entry.size)
    };

    let field = |k: &'static str, v: String| {
        row![
            text(k).size(12).color(pal.text_muted).width(120),
            text(v).size(12).color(pal.text_primary),
        ]
        .spacing(8)
    };

    column![
        text(t(locale, TextKey::CtxProperties)).size(16),
        rule::horizontal(1),
        field(t(locale, TextKey::ColName), entry.name.clone()),
        field(
            t(locale, TextKey::PropsLocation),
            path.to_string_lossy().into_owned(),
        ),
        field(
            t(locale, TextKey::PropsType),
            format_entry_type(entry, locale),
        ),
        field(t(locale, TextKey::PropsSize), size_txt),
        field(
            t(locale, TextKey::PropsAttributes),
            format_entry_attributes(entry),
        ),
        field(
            t(locale, TextKey::PropsModified),
            rc_platform::format_system_time_local(entry.modified),
        ),
        field(
            t(locale, TextKey::PropsAccessed),
            rc_platform::format_system_time_local(entry.accessed),
        ),
        field(
            t(locale, TextKey::PropsCreated),
            rc_platform::format_system_time_local(entry.created),
        ),
        rule::horizontal(1),
        row![
            button(text("System Properties").size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::OpenNativeProperties {
                    pane: app.state.model.active,
                    paths: vec![path.to_path_buf()],
                })),
            space::horizontal(),
            button(text(t(locale, TextKey::AboutClose)).size(12))
                .padding([5, 14])
                .style(theme::primary_button)
                .on_press(Message::Action(UiAction::CloseModal)),
        ],
    ]
    .spacing(10)
    .into()
}

pub fn folder_size<'a>(
    app: &App,
    display_label: &str,
    stats: &FolderSizeStats,
    calculating: bool,
    cancelled: bool,
) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);

    let status_txt = if calculating {
        t(locale, TextKey::FolderSizeCalculating)
    } else if cancelled {
        t(locale, TextKey::FolderSizeCancelled)
    } else {
        t(locale, TextKey::StatusDoneFiles)
    };

    column![
        text(t(locale, TextKey::FolderSizeTitle)).size(16),
        rule::horizontal(1),
        text(display_label.to_string()).size(13),
        container(
            column![
                text(format!("{} ({} B)", format_size(stats.bytes), stats.bytes))
                    .size(18)
                    .color(pal.accent),
                text(format!(
                    "{}: {} · {}: {}",
                    t(locale, TextKey::FolderSizeFilesCount),
                    stats.files,
                    t(locale, TextKey::FolderSizeDirsCount),
                    stats.dirs
                ))
                .size(12)
                .color(pal.text_secondary),
                text(status_txt).size(11).color(pal.text_muted),
            ]
            .spacing(6),
        )
        .padding(12)
        .width(Length::Fill)
        .style(theme::panel_box),
        row![
            space::horizontal(),
            if calculating {
                button(text(t(locale, TextKey::Cancel)).size(12))
                    .padding([5, 12])
                    .style(theme::danger_button)
                    .on_press(Message::Action(UiAction::CancelFolderSize))
            } else {
                button(text(t(locale, TextKey::AboutClose)).size(12))
                    .padding([5, 14])
                    .style(theme::primary_button)
                    .on_press(Message::Action(UiAction::CloseModal))
            },
        ],
    ]
    .spacing(12)
    .into()
}
