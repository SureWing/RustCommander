//! 1:1 GPUI replica pane tab strip: flush rectangular tabs with top accent bar,
//! hairline dividers, color dot, Lucide lock/close icons, and trailing `+` button.

use iced::widget::{button, column, container, mouse_area, row, scrollable, stack, text};
use iced::{Alignment, Element, Length};
use rc_core::{PaneId, TabLockMode};

use crate::app::App;
use crate::message::Message;
use crate::state::{
    layout, localized_tab_title, ContextMenuKind, DropTarget, GestureState, Point2, UiAction,
};
use crate::theme::{self, Palette};
use crate::widgets::icon::{svg_icon, IconName};

pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pane_active = app.state.model.active == pane;
    let tabs = app.state.pane(pane).tabs.tabs();
    let active_idx = app.state.pane(pane).tabs.active_index();
    let pal = Palette::for_mode(app.state.config.theme);
    let ui_fs = app.state.config.ui_font_size;
    let multi_row = app.state.config.tab_multi_row;

    let hover_drop_tab = match &app.state.gesture {
        GestureState::Dragging {
            hover:
                Some(DropTarget::Tab {
                    pane: hp,
                    tab_index,
                    ..
                }),
            ..
        } if *hp == pane => Some(*tab_index),
        GestureState::DraggingTab {
            hover_tab: Some((hp, idx)),
            active: true,
            ..
        } if *hp == pane => Some(*idx),
        _ => None,
    };

    let strip = layout::tab_strip_layout(&app.state, pane);

    let mut rows: Vec<Vec<(usize, f32)>> = Vec::new();
    for slot in &strip.slots {
        while rows.len() <= slot.row {
            rows.push(Vec::new());
        }
        rows[slot.row].push((slot.index, slot.width));
    }
    if rows.is_empty() {
        rows.push(Vec::new());
    }

    let mut row_elements: Vec<Element<'_, Message>> = Vec::with_capacity(rows.len());
    for (r, row_items) in rows.iter().enumerate() {
        let mut items: Vec<Element<'_, Message>> = Vec::with_capacity(row_items.len() * 2 + 1);
        for (i, w) in row_items.iter().copied() {
            let tab = &tabs[i];
            let title = localized_tab_title(tab, locale);
            let is_active = i == active_idx;
            let drop_hl = hover_drop_tab == Some(i);
            let accent_dot = theme::tab_color(tab.color);

            let text_col = if is_active && pane_active {
                pal.text_tab_active
            } else if is_active {
                pal.text_tab_active_inactive_pane
            } else {
                pal.text_tab_inactive
            };

            let mut inner = row![].spacing(4).align_y(Alignment::Center);
            if let Some(c) = accent_dot {
                inner =
                    inner.push(
                        container("")
                            .width(6)
                            .height(6)
                            .style(move |_| container::Style {
                                background: Some(iced::Background::Color(c)),
                                border: iced::Border {
                                    radius: 999.0.into(),
                                    ..iced::Border::default()
                                },
                                ..container::Style::default()
                            }),
                    );
            }
            match tab.lock_mode {
                TabLockMode::Locked => {
                    inner = inner.push(svg_icon(IconName::Lock, ui_fs.max(11.0), pal.warning));
                }
                TabLockMode::LockedAllowDirChange => {
                    inner = inner.push(svg_icon(IconName::LockOpen, ui_fs.max(11.0), pal.accent));
                }
                TabLockMode::Unlocked => {}
            }
            inner = inner.push(
                text(title)
                    .size(ui_fs)
                    .color(text_col)
                    .wrapping(text::Wrapping::None)
                    .width(Length::Fill),
            );
            if tabs.len() > 1 && !tab.lock_mode.is_locked() {
                inner = inner.push(
                    button(svg_icon(
                        IconName::X,
                        (ui_fs - 1.5).max(10.0),
                        pal.text_muted,
                    ))
                    .padding(1)
                    .style(theme::gpui_ghost_button)
                    .on_press(Message::Action(UiAction::RequestCloseTab {
                        pane,
                        index: i,
                    })),
                );
            }

            let base_tab = container(inner)
                .padding([0, 8])
                .width(Length::Fixed(w))
                .height(Length::Fixed(layout::TAB_CHIP_HEIGHT))
                .align_y(Alignment::Center)
                .style(move |t| theme::tab(t, is_active, pane_active, drop_hl));

            // Top accent stripe matching GPUI (`2.5px` active / `1.5px` inactive pane).
            let decorated: Element<'_, Message> = if is_active && !drop_hl {
                let (stripe_h, stripe_col) = if pane_active {
                    (2.5, pal.accent)
                } else {
                    (1.5, pal.border_tab_active_inactive_pane)
                };
                stack![
                    base_tab,
                    container("")
                        .width(Length::Fixed(w))
                        .height(Length::Fixed(stripe_h))
                        .style(move |_| theme::accent_bar(stripe_col)),
                ]
                .into()
            } else {
                base_tab.into()
            };

            items.push(
                mouse_area(decorated)
                    .on_press(Message::Action(UiAction::GestureStartTabDrag {
                        source_pane: pane,
                        source_index: i,
                        origin: Point2::new(0.0, 0.0),
                    }))
                    .on_middle_press(Message::Action(UiAction::RequestCloseTab {
                        pane,
                        index: i,
                    }))
                    .on_right_press(Message::Action(UiAction::OpenContextMenu {
                        pane,
                        kind: ContextMenuKind::Tab { tab_index: i },
                        position: Point2::new(0.0, 0.0),
                    }))
                    .into(),
            );
            // Right hairline divider between tabs (matches GPUI `border_r_1`).
            items.push(
                container("")
                    .width(1)
                    .height(Length::Fixed(layout::TAB_CHIP_HEIGHT))
                    .style(theme::hairline)
                    .into(),
            );
        }

        if r + 1 == rows.len() {
            items.push(
                button(
                    container(svg_icon(IconName::Plus, 13.0, pal.text_secondary))
                        .width(Length::Fill)
                        .height(Length::Fill)
                        .align_x(Alignment::Center)
                        .align_y(Alignment::Center),
                )
                .width(Length::Fixed(layout::TAB_PLUS_WIDTH))
                .height(Length::Fixed(layout::TAB_CHIP_HEIGHT))
                .padding(0)
                .style(theme::gpui_ghost_button)
                .on_press(Message::Action(UiAction::NewTab(pane)))
                .into(),
            );
        }

        row_elements.push(row(items).spacing(0).align_y(Alignment::Center).into());
    }

    let body: Element<'_, Message> = if multi_row {
        column(row_elements).spacing(0).into()
    } else {
        let single = row_elements
            .into_iter()
            .next()
            .unwrap_or_else(|| row![].into());
        scrollable(single)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::hidden(),
            ))
            .width(Length::Fill)
            .into()
    };

    column![
        container(body).width(Length::Fill).style(theme::tab_strip),
        container("")
            .width(Length::Fill)
            .height(1)
            .style(theme::hairline),
    ]
    .width(Length::Fill)
    .into()
}
