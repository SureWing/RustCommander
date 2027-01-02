use iced::widget::{
    button, column, container, mouse_area, row, rule, scrollable, space, text, text_input,
};
use iced::{Alignment, Element, Length};
use rc_core::{t, QuickJumpEngine, QuickJumpScope, TextKey};

use crate::app::App;
use crate::message::Message;
use crate::state::{ModalState, QuickJumpAction, UiAction};
use crate::theme::{self, Palette, RowKind};

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let ModalState::QuickJump {
        query,
        scope,
        hits,
        selected_idx,
        searching,
        engine,
        action_menu_open,
        action_idx,
    } = &app.state.modal
    else {
        return text("").into();
    };

    let scope_btn = |label: &'static str, s: QuickJumpScope| {
        let active = *scope == s;
        button(text(label).size(11))
            .padding([3, 8])
            .style(if active {
                theme::primary_button
            } else {
                theme::flat_button
            })
            .on_press(Message::Action(UiAction::SetQuickJumpScope(s)))
    };

    let engine_txt = match engine {
        Some(QuickJumpEngine::Everything) => t(locale, TextKey::QuickJumpEngineEverything),
        Some(QuickJumpEngine::Spotlight) => t(locale, TextKey::QuickJumpEngineSpotlight),
        Some(QuickJumpEngine::Plocate) => t(locale, TextKey::QuickJumpEnginePlocate),
        Some(QuickJumpEngine::Builtin) => t(locale, TextKey::QuickJumpEngineBuiltin),
        None => "",
    };

    let mut list = column![].spacing(1).width(Length::Fill);
    if hits.is_empty() {
        let empty_msg = if *searching {
            t(locale, TextKey::QuickJumpSearching)
        } else if query.trim().is_empty() {
            t(locale, TextKey::QuickJumpPlaceholder)
        } else {
            t(locale, TextKey::QuickJumpNoHits)
        };
        list = list.push(container(text(empty_msg).size(12).color(pal.text_muted)).padding(14));
    } else {
        for (i, hit) in hits.iter().take(120).enumerate() {
            let is_sel = i == *selected_idx;
            let row_kind = if is_sel {
                RowKind::Selected
            } else {
                RowKind::Normal
            };
            let line = row![
                crate::widgets::icon::svg_icon(
                    if hit.is_dir {
                        crate::widgets::icon::IconName::Folder
                    } else {
                        crate::widgets::icon::IconName::File
                    },
                    14.0,
                    if is_sel {
                        if hit.is_dir {
                            pal.folder_icon_on_selected
                        } else {
                            pal.text_on_selected
                        }
                    } else if hit.is_dir {
                        pal.folder_icon
                    } else {
                        pal.file_icon
                    },
                ),
                column![
                    text(hit.name.clone())
                        .size(12)
                        .wrapping(text::Wrapping::None),
                    text(hit.parent_display.clone())
                        .size(10)
                        .color(if is_sel {
                            pal.text_on_selected_muted
                        } else {
                            pal.text_muted
                        })
                        .wrapping(text::Wrapping::None),
                ]
                .width(Length::Fill),
            ]
            .spacing(6)
            .align_y(Alignment::Center);

            list = list.push(
                mouse_area(
                    container(line)
                        .padding([4, 8])
                        .width(Length::Fill)
                        .style(move |th| theme::row(th, row_kind, true, i % 2 == 1, None)),
                )
                .on_press(Message::Action(UiAction::SelectQuickJumpHit(i)))
                .on_double_click(Message::Action(
                    UiAction::ExecuteQuickJumpAction {
                        hit_index: i,
                        action: QuickJumpAction::Open,
                    },
                )),
            );
        }
    }

    let mut body = column![
        text_input(t(locale, TextKey::QuickJumpPlaceholder), query)
            .id(super::quick_jump_input_id())
            .size(14)
            .padding([7, 10])
            .on_input(|s| Message::Action(UiAction::SetQuickJumpQuery(s)))
            .on_submit(Message::Action(UiAction::SubmitModal)),
        row![
            scope_btn(
                t(locale, TextKey::QuickJumpScopeAll),
                QuickJumpScope::AllDrives
            ),
            scope_btn(
                t(locale, TextKey::QuickJumpScopeCurrent),
                QuickJumpScope::CurrentDir
            ),
            scope_btn(
                t(locale, TextKey::QuickJumpScopeDrive),
                QuickJumpScope::CurrentDrive
            ),
            space::horizontal(),
            text(engine_txt).size(11).color(pal.text_muted),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
        rule::horizontal(1),
        container(scrollable(list).height(280))
            .width(Length::Fill)
            .style(theme::panel_box),
    ]
    .spacing(8);

    if *action_menu_open && !hits.is_empty() {
        let actions = [
            (t(locale, TextKey::QuickJumpActOpen), QuickJumpAction::Open),
            (
                t(locale, TextKey::QuickJumpActLocate),
                QuickJumpAction::Locate,
            ),
            (
                t(locale, TextKey::QuickJumpActNewTab),
                QuickJumpAction::NewTab,
            ),
            (
                t(locale, TextKey::QuickJumpActOpposite),
                QuickJumpAction::OppositePane,
            ),
            (
                t(locale, TextKey::QuickJumpActCopyPath),
                QuickJumpAction::CopyPath,
            ),
            (
                t(locale, TextKey::QuickJumpActTerminal),
                QuickJumpAction::OpenTerminal,
            ),
            (
                t(locale, TextKey::QuickJumpActReveal),
                QuickJumpAction::RevealInSystem,
            ),
        ];
        let mut act_row = row![].spacing(4);
        for (idx, (label, act)) in actions.iter().enumerate() {
            let active = idx == *action_idx;
            act_row = act_row.push(
                button(text(*label).size(11))
                    .padding([3, 7])
                    .style(if active {
                        theme::primary_button
                    } else {
                        theme::flat_button
                    })
                    .on_press(Message::Action(UiAction::ExecuteQuickJumpAction {
                        hit_index: *selected_idx,
                        action: *act,
                    })),
            );
        }
        body = body.push(
            scrollable(act_row).direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(2).scroller_width(2),
            )),
        );
    }

    body.push(
        row![
            text(if hits.len() > 120 {
                format!(
                    "Showing first 120 of {} · Enter: Open · Tab: Actions · Esc: Close",
                    hits.len()
                )
            } else {
                "Enter: Open · Tab: Actions · Esc: Close".to_string()
            })
            .size(11)
            .color(pal.text_muted),
            space::horizontal(),
            button(text(t(locale, TextKey::QuickJumpActionTitle)).size(11))
                .padding([3, 8])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::ToggleQuickJumpActionMenu)),
            button(text(t(locale, TextKey::Cancel)).size(11))
                .padding([3, 8])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::CloseModal)),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    )
    .into()
}
