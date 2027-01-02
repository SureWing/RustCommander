use std::path::PathBuf;

use iced::widget::{button, column, container, row, rule, space, text};
use iced::{Alignment, Element, Length};
use rc_core::{t, PaneId, TabId, TextKey};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme::{self, Palette};

pub fn delete<'a>(app: &App, paths: &[PathBuf], permanent: bool) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);

    let (title, body, btn_label) = if permanent {
        (
            t(locale, TextKey::ConfirmPermDeleteTitle),
            t(locale, TextKey::ConfirmPermDeleteBody),
            t(locale, TextKey::ConfirmPermDeleteBtn),
        )
    } else {
        (
            t(locale, TextKey::ConfirmTrashDeleteTitle),
            t(locale, TextKey::ConfirmTrashDeleteBody),
            t(locale, TextKey::ConfirmTrashDeleteBtn),
        )
    };

    let preview: Vec<String> = paths
        .iter()
        .take(5)
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let mut preview_col = column![].spacing(2);
    for p in preview {
        preview_col = preview_col.push(text(p).size(11).color(pal.text_secondary));
    }
    if paths.len() > 5 {
        preview_col = preview_col.push(
            text(format!("… (+{} more)", paths.len() - 5))
                .size(11)
                .color(pal.text_muted),
        );
    }

    column![
        text(title)
            .size(16)
            .color(if permanent { pal.danger } else { pal.warning }),
        rule::horizontal(1),
        text(body).size(12),
        container(preview_col)
            .padding(8)
            .width(Length::Fill)
            .style(theme::panel_box),
        row![
            space::horizontal(),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
            button(text(btn_label).size(12))
                .padding([5, 14])
                .style(if permanent {
                    theme::danger_button
                } else {
                    theme::primary_button
                })
                .on_press(Message::Action(UiAction::ConfirmDeleteExecute)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .into()
}

pub fn close_locked_tab<'a>(
    app: &App,
    pane: PaneId,
    tab_id: TabId,
    title: &str,
) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);

    column![
        text(t(locale, TextKey::ConfirmCloseLockedTabTitle))
            .size(16)
            .color(pal.warning),
        rule::horizontal(1),
        iced::widget::row![
            crate::widgets::icon::svg_icon(
                crate::widgets::icon::IconName::Lock,
                14.0,
                pal.warning,
            ),
            text(title.to_string()).size(13),
        ]
        .spacing(6)
        .align_y(iced::Alignment::Center),
        text(t(locale, TextKey::ConfirmCloseLockedTabBody))
            .size(12)
            .color(pal.text_secondary),
        row![
            space::horizontal(),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
            button(text(t(locale, TextKey::ConfirmCloseLockedTabBtn)).size(12))
                .padding([5, 14])
                .style(theme::danger_button)
                .on_press(Message::Action(UiAction::ForceCloseTabById {
                    pane,
                    tab_id,
                })),
        ]
        .spacing(8),
    ]
    .spacing(12)
    .into()
}
