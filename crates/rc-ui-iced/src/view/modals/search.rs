use iced::widget::{
    button, checkbox, column, container, mouse_area, row, rule, scrollable, space, text, text_input,
};
use iced::{Alignment, Element, Length};
use rc_core::{t, QuickJumpEngine, TextKey};

use crate::app::App;
use crate::message::Message;
use crate::state::{ModalState, UiAction};
use crate::theme::{self, Palette, RowKind};
use crate::view::file_list::format_size;

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let ModalState::Search {
        root,
        name_query,
        content_query,
        hits,
        searching,
        scanned,
        matched,
        case_sensitive,
        use_regex,
        include_subdirs,
        engine,
        error,
        selected_idx,
    } = &app.state.modal
    else {
        return text("").into();
    };

    let engine_txt = match engine {
        Some(QuickJumpEngine::Everything) => t(locale, TextKey::SearchUsingEverything),
        Some(QuickJumpEngine::Spotlight) => t(locale, TextKey::SearchUsingSpotlight),
        Some(QuickJumpEngine::Plocate) => t(locale, TextKey::SearchUsingPlocate),
        _ => t(locale, TextKey::SearchUsingBuiltin),
    };

    let mut list = column![].spacing(1).width(Length::Fill);
    if hits.is_empty() {
        list = list.push(
            container(
                text(if *searching {
                    t(locale, TextKey::StatusLoading)
                } else {
                    t(locale, TextKey::SearchEmptyHint)
                })
                .size(12)
                .color(pal.text_muted),
            )
            .padding(16),
        );
    } else {
        for (i, hit) in hits.iter().take(500).enumerate() {
            let is_sel = i == *selected_idx;
            let row_kind = if is_sel {
                RowKind::Selected
            } else {
                RowKind::Normal
            };
            let line = row![
                crate::widgets::icon::svg_icon(
                    crate::widgets::icon::entry_icon_name(&hit.entry),
                    14.0,
                    if is_sel {
                        if hit.entry.is_dir() {
                            pal.folder_icon_on_selected
                        } else {
                            pal.text_on_selected
                        }
                    } else if hit.entry.is_dir() {
                        pal.folder_icon
                    } else {
                        pal.file_icon
                    },
                ),
                text(hit.entry.name.clone())
                    .size(12)
                    .width(Length::FillPortion(35))
                    .wrapping(text::Wrapping::None),
                text(hit.entry.path.to_string_lossy().into_owned())
                    .size(11)
                    .color(if is_sel {
                        pal.text_on_selected_muted
                    } else {
                        pal.text_muted
                    })
                    .width(Length::FillPortion(50))
                    .wrapping(text::Wrapping::None),
                text(if hit.entry.is_dir() {
                    "<DIR>".into()
                } else {
                    format_size(hit.entry.size)
                })
                .size(11)
                .width(72),
            ]
            .spacing(6)
            .align_y(Alignment::Center);

            list = list.push(
                mouse_area(
                    container(line)
                        .padding([3, 6])
                        .width(Length::Fill)
                        .style(move |th| theme::row(th, row_kind, true, i % 2 == 1, None)),
                )
                .on_press(Message::Action(UiAction::SelectSearchHit(i)))
                .on_double_click(Message::Action(UiAction::OpenSearchHit(i))),
            );
        }
    }

    let action_btn = if *searching {
        button(text(t(locale, TextKey::SearchStop)).size(12))
            .padding([5, 14])
            .style(theme::danger_button)
            .on_press(Message::Action(UiAction::StopSearch))
    } else {
        button(text(t(locale, TextKey::SearchStart)).size(12))
            .padding([5, 14])
            .style(theme::primary_button)
            .on_press(Message::Action(UiAction::StartSearch))
    };

    let mut col = column![
        row![
            text(t(locale, TextKey::SearchTitle)).size(16),
            space::horizontal(),
            text(engine_txt).size(11).color(pal.text_muted),
        ]
        .align_y(Alignment::Center),
        rule::horizontal(1),
        row![
            text(t(locale, TextKey::SearchScopeLabel))
                .size(12)
                .width(72),
            text_input("", root)
                .size(12)
                .padding([4, 8])
                .on_input(|s| Message::Action(UiAction::SetSearchRoot(s))),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            text(t(locale, TextKey::NameLabel)).size(12).width(72),
            text_input(t(locale, TextKey::SearchNamePlaceholder), name_query)
                .id(super::search_name_input_id())
                .size(12)
                .padding([4, 8])
                .on_input(|s| Message::Action(UiAction::SetSearchName(s)))
                .on_submit(Message::Action(UiAction::StartSearch)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            text(t(locale, TextKey::ContentLabel)).size(12).width(72),
            text_input(t(locale, TextKey::SearchContentPlaceholder), content_query)
                .size(12)
                .padding([4, 8])
                .on_input(|s| Message::Action(UiAction::SetSearchContent(s)))
                .on_submit(Message::Action(UiAction::StartSearch)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
        row![
            checkbox(*case_sensitive)
                .label(t(locale, TextKey::SearchCaseSensitive))
                .on_toggle(|_| Message::Action(UiAction::ToggleSearchCaseSensitive)),
            checkbox(*use_regex)
                .label(t(locale, TextKey::SearchRegex))
                .on_toggle(|_| Message::Action(UiAction::ToggleSearchRegex)),
            checkbox(*include_subdirs)
                .label(t(locale, TextKey::SearchIncludeSubdirs))
                .on_toggle(|_| Message::Action(UiAction::ToggleSearchIncludeSubdirs)),
            space::horizontal(),
            action_btn,
        ]
        .spacing(10)
        .align_y(Alignment::Center),
    ]
    .spacing(8);

    if let Some(err) = error {
        col = col.push(text(err.clone()).size(12).color(pal.danger));
    }

    col.push(
        container(scrollable(list).height(260))
            .width(Length::Fill)
            .style(theme::panel_box),
    )
    .push(
        row![
            text(if hits.len() > 500 {
                format!("Scanned: {scanned} · Matched: {matched} (showing first 500)")
            } else {
                format!("Scanned: {scanned} · Matched: {matched}")
            })
            .size(11)
            .color(pal.text_muted),
            space::horizontal(),
            button(text(t(locale, TextKey::FeedToListbox)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press_maybe(
                    (!hits.is_empty()).then_some(Message::Action(UiAction::FeedSearchToPanel))
                ),
            button(text(t(locale, TextKey::Cancel)).size(12))
                .padding([5, 12])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .into()
}
