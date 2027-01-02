use std::path::PathBuf;

use iced::widget::{button, column, rule, scrollable, text};
use iced::{Element, Length};
use rc_core::{detect_archive_format, t, ColumnKind, PaneId, TabLockMode, TextKey, TransferKind};
use rc_platform::{ClipboardOp, SendToTarget};
use rc_vfs::VfsPath;

use crate::app::App;
use crate::message::Message;
use crate::state::{ContextMenuKind, Point2, UiAction};
use crate::theme::{self, Palette};
use crate::view::file_list::column_title;
use crate::widgets::icon::{svg_icon, IconName};

fn item_icon<'a>(
    icon: Option<IconName>,
    icon_color: iced::Color,
    label: String,
    action: UiAction,
    close_first: bool,
) -> Element<'a, Message> {
    let msg = if close_first {
        Message::Action(UiAction::MenuInvoke(Box::new(action)))
    } else {
        Message::Action(action)
    };
    let content: Element<'_, Message> = if let Some(ic) = icon {
        iced::widget::row![
            svg_icon(ic, 13.0, icon_color),
            text(label).size(12).wrapping(text::Wrapping::None),
        ]
        .spacing(8)
        .align_y(iced::Alignment::Center)
        .into()
    } else {
        text(label).size(12).wrapping(text::Wrapping::None).into()
    };
    button(content)
        .width(Length::Fill)
        .padding([5, 10])
        .style(theme::menu_item_button)
        .on_press(msg)
        .into()
}

fn item<'a>(label: String, action: UiAction, close_first: bool) -> Element<'a, Message> {
    item_icon(None, iced::Color::TRANSPARENT, label, action, close_first)
}

pub fn context_menu<'a>(app: &App, pane: PaneId, kind: &ContextMenuKind) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let mut col = column![].spacing(1).width(Length::Fill);

    match kind {
        ContextMenuKind::Item { target, is_dir } => {
            let t_path = target.clone();
            let dir_flag = *is_dir;
            col = col.push(item_icon(
                Some(if dir_flag {
                    IconName::FolderOpen
                } else {
                    IconName::ExternalLink
                }),
                pal.text_secondary,
                t(locale, TextKey::CtxOpen).into(),
                if dir_flag {
                    UiAction::NavigatePane {
                        pane,
                        path: VfsPath::Local(t_path.clone()),
                    }
                } else {
                    UiAction::OpenSelectedWithSystem(pane)
                },
                true,
            ));
            if dir_flag {
                col = col.push(item_icon(
                    Some(IconName::Plus),
                    pal.text_secondary,
                    t(locale, TextKey::CtxOpenInNewTab).into(),
                    UiAction::NewTabAt {
                        pane,
                        path: VfsPath::Local(t_path.clone()),
                    },
                    true,
                ));
                col = col.push(item_icon(
                    Some(IconName::Columns2),
                    pal.text_secondary,
                    t(locale, TextKey::CtxOpenInOppositePane).into(),
                    UiAction::NavigatePane {
                        pane: pane.opposite(),
                        path: VfsPath::Local(t_path.clone()),
                    },
                    true,
                ));
            }
            col = col.push(rule::horizontal(1));
            col = col.push(item_icon(
                Some(IconName::Copy),
                pal.text_secondary,
                t(locale, TextKey::CtxCopyToOpposite).into(),
                UiAction::CopyToOpposite,
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::ArrowRight),
                pal.text_secondary,
                t(locale, TextKey::CtxMoveToOpposite).into(),
                UiAction::MoveToOpposite,
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::ClipboardCopy),
                pal.text_secondary,
                t(locale, TextKey::CtxClipCopy).into(),
                UiAction::ClipboardCopyOrCut(ClipboardOp::Copy),
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::Scissors),
                pal.text_secondary,
                t(locale, TextKey::CtxClipCut).into(),
                UiAction::ClipboardCopyOrCut(ClipboardOp::Cut),
                true,
            ));
            col = col.push(rule::horizontal(1));
            col = col.push(item_icon(
                Some(IconName::FileArchive),
                pal.text_secondary,
                t(locale, TextKey::CtxCompressZip).into(),
                UiAction::CompressToZip {
                    pane,
                    target: t_path.clone(),
                },
                true,
            ));
            if detect_archive_format(&t_path).is_some() {
                col = col.push(item_icon(
                    Some(IconName::FolderOpen),
                    pal.text_secondary,
                    t(locale, TextKey::CtxExtractHere).into(),
                    UiAction::ExtractArchive {
                        archive_path: t_path.clone(),
                        into_subfolder: false,
                    },
                    true,
                ));
                col = col.push(item_icon(
                    Some(IconName::FolderPlus),
                    pal.text_secondary,
                    t(locale, TextKey::CtxExtractToFolder).into(),
                    UiAction::ExtractArchive {
                        archive_path: t_path.clone(),
                        into_subfolder: true,
                    },
                    true,
                ));
            }
            col = col.push(rule::horizontal(1));
            col = col.push(item_icon(
                Some(IconName::Pencil),
                pal.text_secondary,
                t(locale, TextKey::CtxRename).into(),
                UiAction::OpenRenameModalFor {
                    pane,
                    target: t_path.clone(),
                    is_dir: dir_flag,
                },
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::Trash),
                pal.warning,
                t(locale, TextKey::CtxDelete).into(),
                UiAction::RequestDeletePaths {
                    pane,
                    paths: app.state.pane(pane).effective_selection(),
                    permanent: false,
                },
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::TriangleAlert),
                pal.danger,
                t(locale, TextKey::CtxPermanentDelete).into(),
                UiAction::RequestDeletePaths {
                    pane,
                    paths: app.state.pane(pane).effective_selection(),
                    permanent: true,
                },
                true,
            ));
            col = col.push(rule::horizontal(1));
            col = col.push(item_icon(
                Some(IconName::ChartPie),
                pal.text_secondary,
                t(locale, TextKey::BtnFolderSize).into(),
                UiAction::OpenFolderSize {
                    pane,
                    targets: Some(vec![t_path.clone()]),
                },
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::Info),
                pal.text_secondary,
                t(locale, TextKey::CtxProperties).into(),
                UiAction::OpenProperties {
                    pane,
                    path: t_path.clone(),
                },
                true,
            ));
            if cfg!(windows) {
                col = col.push(item_icon(
                    Some(IconName::ExternalLink),
                    pal.text_secondary,
                    t(locale, TextKey::CtxSendTo).into(),
                    UiAction::OpenSendToMenu {
                        pane,
                        paths: app.state.pane(pane).effective_selection(),
                        position: Point2::new(280.0, 200.0),
                    },
                    true,
                ));
                col = col.push(item_icon(
                    Some(IconName::Settings),
                    pal.text_secondary,
                    t(locale, TextKey::BtnSystemMenu).into(),
                    UiAction::OpenNativeContextMenu {
                        pane,
                        target: Some(t_path),
                        bg: false,
                        extended_verbs: false,
                    },
                    true,
                ));
            } else {
                let reveal_key = if cfg!(target_os = "macos") {
                    TextKey::CtxRevealInFinder
                } else {
                    TextKey::CtxOpenInFileManager
                };
                col = col.push(item_icon(
                    Some(IconName::FolderOpen),
                    pal.text_secondary,
                    t(locale, reveal_key).into(),
                    UiAction::RevealInSystem(t_path),
                    true,
                ));
            }
        }
        ContextMenuKind::BlankArea => {
            col = col.push(item_icon(
                Some(IconName::ClipboardPaste),
                pal.text_secondary,
                t(locale, TextKey::CtxClipPaste).into(),
                UiAction::ClipboardPaste,
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::FolderPlus),
                pal.text_secondary,
                t(locale, TextKey::CtxNewFolder).into(),
                UiAction::OpenNewItemModal { pane, is_dir: true },
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::FilePlus),
                pal.text_secondary,
                t(locale, TextKey::CtxNewFile).into(),
                UiAction::OpenNewItemModal {
                    pane,
                    is_dir: false,
                },
                true,
            ));
            col = col.push(rule::horizontal(1));
            col = col.push(item_icon(
                Some(IconName::RefreshCw),
                pal.text_secondary,
                t(locale, TextKey::CtxRefresh).into(),
                UiAction::Refresh(pane),
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::Eye),
                pal.text_secondary,
                t(locale, TextKey::CtxShowHidden).into(),
                UiAction::ToggleHidden,
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::ClipboardCopy),
                pal.text_secondary,
                t(locale, TextKey::CtxCopyCurrentPath).into(),
                UiAction::CopyCurrentPath(pane),
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::Star),
                pal.text_secondary,
                t(locale, TextKey::CtxAddToHotlist).into(),
                UiAction::AddCurrentToHotlist(pane),
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::SquareTerminal),
                pal.text_secondary,
                t(locale, TextKey::BtnOpenTerminal).into(),
                UiAction::OpenTerminalAt(pane),
                true,
            ));
            if cfg!(windows) {
                col = col.push(item(
                    t(locale, TextKey::BtnSystemMenu).into(),
                    UiAction::OpenNativeContextMenu {
                        pane,
                        target: None,
                        bg: true,
                        extended_verbs: false,
                    },
                    true,
                ));
            } else if let Some(dir) = app.state.pane(pane).current_path().as_local() {
                let reveal_key = if cfg!(target_os = "macos") {
                    TextKey::CtxRevealInFinder
                } else {
                    TextKey::CtxOpenInFileManager
                };
                col = col.push(item(
                    t(locale, reveal_key).into(),
                    UiAction::RevealInSystem(dir.to_path_buf()),
                    true,
                ));
            }
        }
        ContextMenuKind::Tab { tab_index } => {
            let idx = *tab_index;
            let lock_mode = app
                .state
                .pane(pane)
                .tabs
                .tabs()
                .get(idx)
                .map(|t| t.lock_mode)
                .unwrap_or(TabLockMode::Unlocked);
            col = col.push(item_icon(
                Some(IconName::Plus),
                pal.text_secondary,
                t(locale, TextKey::CtxNewTab).into(),
                UiAction::NewTab(pane),
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::CopyPlus),
                pal.text_secondary,
                t(locale, TextKey::CtxDuplicateTab).into(),
                UiAction::DuplicateTab { pane, index: idx },
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::Pencil),
                pal.text_secondary,
                t(locale, TextKey::BtnSetAlias).into(),
                UiAction::OpenTabAliasModal {
                    pane,
                    tab_id: app
                        .state
                        .pane(pane)
                        .tabs
                        .tabs()
                        .get(idx)
                        .map(|t| t.id)
                        .unwrap_or(rc_core::TabId(0)),
                },
                true,
            ));
            col = col.push(rule::horizontal(1));
            if lock_mode == TabLockMode::Unlocked {
                col = col.push(item_icon(
                    Some(IconName::Lock),
                    pal.warning,
                    t(locale, TextKey::BtnLockTab).into(),
                    UiAction::SetTabLockMode {
                        pane,
                        index: idx,
                        mode: TabLockMode::Locked,
                    },
                    true,
                ));
                col = col.push(item_icon(
                    Some(IconName::LockOpen),
                    pal.accent,
                    t(locale, TextKey::BtnLockAllowDir).into(),
                    UiAction::SetTabLockMode {
                        pane,
                        index: idx,
                        mode: TabLockMode::LockedAllowDirChange,
                    },
                    true,
                ));
            } else {
                col = col.push(item_icon(
                    Some(IconName::LockOpen),
                    pal.text_secondary,
                    t(locale, TextKey::BtnUnlockTab).into(),
                    UiAction::SetTabLockMode {
                        pane,
                        index: idx,
                        mode: TabLockMode::Unlocked,
                    },
                    true,
                ));
            }
            col = col.push(rule::horizontal(1));
            col = col.push(item_icon(
                Some(IconName::X),
                pal.text_secondary,
                t(locale, TextKey::CtxCloseOtherTabs).into(),
                UiAction::CloseOtherTabs {
                    pane,
                    keep_index: idx,
                },
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::ArrowRight),
                pal.text_secondary,
                t(locale, TextKey::CtxCloseTabsRight).into(),
                UiAction::CloseTabsToRight {
                    pane,
                    from_index: idx,
                },
                true,
            ));
            col = col.push(item_icon(
                Some(IconName::X),
                pal.danger,
                t(locale, TextKey::BtnCloseTab).into(),
                UiAction::RequestCloseTab { pane, index: idx },
                true,
            ));
        }
        ContextMenuKind::ColumnHeader => {
            col = col.push(
                text(t(locale, TextKey::CtxColumnsTitle))
                    .size(11)
                    .color(pal.text_muted),
            );
            let col_cfg = app.state.config.columns(pane);
            for &c in &ColumnKind::ALL {
                let visible = col_cfg.is_column_visible(c);
                let mark_el: Element<'_, Message> = if visible {
                    crate::widgets::icon::svg_icon(
                        crate::widgets::icon::IconName::Check,
                        12.0,
                        pal.accent,
                    )
                    .into()
                } else {
                    iced::widget::container("").width(12).height(12).into()
                };
                col = col.push(
                    button(
                        iced::widget::row![
                            mark_el,
                            text(column_title(locale, c))
                                .size(12)
                                .wrapping(text::Wrapping::None),
                        ]
                        .spacing(6)
                        .align_y(iced::Alignment::Center),
                    )
                    .width(Length::Fill)
                    .padding([5, 10])
                    .style(theme::menu_item_button)
                    .on_press(Message::Action(UiAction::SetColumnVisible {
                        pane,
                        col: c,
                        visible: !visible,
                    })),
                );
            }
        }
    }

    col.into()
}

pub fn right_drag_menu<'a>(
    app: &App,
    count: usize,
    _target_dir: &std::path::Path,
) -> Element<'a, Message> {
    let locale = app.state.locale();
    column![
        text(format!("{count} items")).size(11),
        rule::horizontal(1),
        item(
            t(locale, TextKey::DragCopyHere).into(),
            UiAction::RightDragChoose {
                kind: Some(TransferKind::Copy),
            },
            true,
        ),
        item(
            t(locale, TextKey::DragMoveHere).into(),
            UiAction::RightDragChoose {
                kind: Some(TransferKind::Move),
            },
            true,
        ),
        rule::horizontal(1),
        item(
            t(locale, TextKey::Cancel).into(),
            UiAction::RightDragChoose { kind: None },
            true,
        ),
    ]
    .spacing(2)
    .into()
}

pub fn tab_drop_menu<'a>(
    app: &App,
    source_pane: PaneId,
    source_index: usize,
    target_pane: PaneId,
    target_index: usize,
) -> Element<'a, Message> {
    let locale = app.state.locale();
    column![
        item(
            t(locale, TextKey::TabDropMove).into(),
            UiAction::TransferTab {
                source_pane,
                source_index,
                target_pane,
                target_index,
                clone: false,
            },
            true,
        ),
        item(
            t(locale, TextKey::TabDropCopy).into(),
            UiAction::TransferTab {
                source_pane,
                source_index,
                target_pane,
                target_index,
                clone: true,
            },
            true,
        ),
        rule::horizontal(1),
        item(
            t(locale, TextKey::Cancel).into(),
            UiAction::CloseModal,
            true
        ),
    ]
    .spacing(2)
    .into()
}

pub fn sendto_menu<'a>(
    app: &App,
    paths: &[PathBuf],
    targets: &[SendToTarget],
) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let mut col = column![].spacing(2).width(Length::Fill);
    if targets.is_empty() {
        col = col.push(
            text(t(locale, TextKey::SendToEmpty))
                .size(12)
                .color(pal.text_muted),
        );
    } else {
        for tgt in targets {
            col = col.push(item(
                tgt.display_name.clone(),
                UiAction::InvokeSendTo {
                    target: tgt.clone(),
                    paths: paths.to_vec(),
                },
                true,
            ));
        }
    }
    col = col.push(rule::horizontal(1));
    col = col.push(item(
        t(locale, TextKey::SendToOpenFolder).into(),
        UiAction::OpenSendToFolder,
        true,
    ));
    col = col.push(item(
        t(locale, TextKey::Cancel).into(),
        UiAction::CloseModal,
        true,
    ));
    scrollable(col).height(iced::Length::Shrink).into()
}
