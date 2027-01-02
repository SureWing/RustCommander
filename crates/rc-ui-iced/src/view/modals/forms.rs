use iced::widget::{button, column, container, row, rule, scrollable, space, text, text_input};
use iced::{Alignment, Element, Length};
use rc_core::{t, TabColor, TextKey};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme::{self, Palette};

pub fn rename<'a>(
    app: &App,
    _is_dir: bool,
    value: &str,
    stem_selected: bool,
    error: Option<&str>,
) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let mut col = column![
        text(t(locale, TextKey::RenameTitle)).size(16),
        rule::horizontal(1),
        text_input("", value)
            .id(super::modal_text_input_id())
            .size(13)
            .padding([6, 8])
            .on_input(|s| Message::Action(UiAction::SetModalText(s)))
            .on_submit(Message::Action(UiAction::SubmitModal)),
    ]
    .spacing(10);

    if let Some(err) = error {
        col = col.push(text(err.to_string()).size(12).color(pal.danger));
    }

    col.push(
        row![
            button(text(if stem_selected { "F2: All" } else { "F2: Stem" }).size(11))
                .padding([4, 8])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::ToggleRenameStemSelection)),
            space::horizontal(),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
            button(text(t(locale, TextKey::Confirm)).size(12))
                .padding([5, 14])
                .style(theme::primary_button)
                .on_press(Message::Action(UiAction::SubmitModal)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .into()
}

pub fn new_item<'a>(
    app: &App,
    is_dir: bool,
    value: &str,
    error: Option<&str>,
) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let title = if is_dir {
        t(locale, TextKey::NewFolderTitle)
    } else {
        t(locale, TextKey::NewFileTitle)
    };
    let mut col = column![
        text(title).size(16),
        rule::horizontal(1),
        text_input("", value)
            .id(super::modal_text_input_id())
            .size(13)
            .padding([6, 8])
            .on_input(|s| Message::Action(UiAction::SetModalText(s)))
            .on_submit(Message::Action(UiAction::SubmitModal)),
    ]
    .spacing(10);
    if let Some(err) = error {
        col = col.push(text(err.to_string()).size(12).color(pal.danger));
    }
    col.push(
        row![
            space::horizontal(),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
            button(text(t(locale, TextKey::Confirm)).size(12))
                .padding([5, 14])
                .style(theme::primary_button)
                .on_press(Message::Action(UiAction::SubmitModal)),
        ]
        .spacing(6),
    )
    .into()
}

pub fn address_bar<'a>(app: &App, value: &str, error: Option<&str>) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let mut col = column![
        text(t(locale, TextKey::AddressBarTitle)).size(16),
        rule::horizontal(1),
        text_input("/path or ~/dir or drives:", value)
            .id(super::modal_text_input_id())
            .size(13)
            .padding([6, 8])
            .on_input(|s| Message::Action(UiAction::SetModalText(s)))
            .on_submit(Message::Action(UiAction::SubmitModal)),
    ]
    .spacing(10);
    if let Some(err) = error {
        col = col.push(text(err.to_string()).size(12).color(pal.danger));
    }
    col.push(
        row![
            space::horizontal(),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
            button(text(t(locale, TextKey::Confirm)).size(12))
                .padding([5, 14])
                .style(theme::primary_button)
                .on_press(Message::Action(UiAction::SubmitModal)),
        ]
        .spacing(6),
    )
    .into()
}

pub fn tab_alias<'a>(app: &App, value: &str, color: TabColor) -> Element<'a, Message> {
    let locale = app.state.locale();
    let colors = [
        (TabColor::None, t(locale, TextKey::ColorNone)),
        (TabColor::Blue, "●"),
        (TabColor::Green, "●"),
        (TabColor::Amber, "●"),
        (TabColor::Red, "●"),
        (TabColor::Purple, "●"),
        (TabColor::Teal, "●"),
    ];
    let mut color_row = row![].spacing(4).align_y(Alignment::Center);
    for (c, lbl) in colors {
        let active = c == color;
        let dot = match theme::tab_color(c) {
            Some(col) => text(lbl).size(14).color(col),
            None => text(lbl).size(11),
        };
        color_row = color_row.push(
            button(dot)
                .padding([4, 8])
                .style(if active {
                    theme::primary_button
                } else {
                    theme::flat_button
                })
                .on_press(Message::Action(UiAction::SetTabAliasColor(c))),
        );
    }

    column![
        text(t(locale, TextKey::TabAliasTitle)).size(16),
        rule::horizontal(1),
        text_input("", value)
            .id(super::modal_text_input_id())
            .size(13)
            .padding([6, 8])
            .on_input(|s| Message::Action(UiAction::SetTabAliasText(s)))
            .on_submit(Message::Action(UiAction::SubmitTabAlias)),
        color_row,
        row![
            space::horizontal(),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
            button(text(t(locale, TextKey::Confirm)).size(12))
                .padding([5, 14])
                .style(theme::primary_button)
                .on_press(Message::Action(UiAction::SubmitTabAlias)),
        ]
        .spacing(6),
    ]
    .spacing(10)
    .into()
}

pub fn hotlist<'a>(app: &App, new_label: &str) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let active = app.state.model.active;
    let current_path = app
        .state
        .pane(active)
        .current_path()
        .as_local()
        .map(|p| p.to_path_buf());

    let mut list = column![].spacing(4).width(Length::Fill);
    if app.state.hotlist.items.is_empty() {
        list = list.push(
            container(
                text(t(locale, TextKey::EmptyItems))
                    .size(12)
                    .color(pal.text_muted),
            )
            .padding(14),
        );
    } else {
        for (i, item) in app.state.hotlist.items.iter().enumerate() {
            list = list.push(
                row![
                    button(
                        column![
                            row![
                                crate::widgets::icon::svg_icon(
                                    crate::widgets::icon::IconName::Star,
                                    13.0,
                                    pal.accent,
                                ),
                                text(item.title.clone()).size(12),
                            ]
                            .spacing(6)
                            .align_y(iced::Alignment::Center),
                            text(item.path.to_string_lossy().into_owned())
                                .size(10)
                                .color(pal.text_muted)
                                .wrapping(text::Wrapping::None),
                        ]
                        .width(Length::Fill),
                    )
                    .width(Length::Fill)
                    .padding([4, 8])
                    .style(theme::menu_item_button)
                    .on_press(Message::Action(UiAction::JumpHotlistItem(i))),
                    button(text("×").size(12).color(pal.danger))
                        .padding([4, 8])
                        .style(theme::flat_button)
                        .on_press(Message::Action(UiAction::RemoveHotlistItem(i))),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            );
        }
    }

    let add_action = current_path.as_ref().map(|path| {
        Message::Action(UiAction::AddHotlistItem {
            label: new_label.to_string(),
            path: path.clone(),
        })
    });
    let mut input = text_input(t(locale, TextKey::HotlistAddCurrent), new_label)
        .size(12)
        .padding([5, 8])
        .on_input(|s| Message::Action(UiAction::SetHotlistNewLabel(s)));
    if let Some(act) = add_action.clone() {
        input = input.on_submit(act);
    }

    column![
        text(t(locale, TextKey::HotlistSection)).size(16),
        rule::horizontal(1),
        container(scrollable(list).height(260))
            .width(Length::Fill)
            .style(theme::panel_box),
        row![
            input,
            button(text(t(locale, TextKey::HotlistAddCurrent)).size(12))
                .padding([5, 12])
                .style(theme::primary_button)
                .on_press_maybe(add_action),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(10)
    .into()
}
