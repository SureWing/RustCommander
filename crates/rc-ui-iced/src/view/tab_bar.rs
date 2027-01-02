//! Pane tab strip: lock badges, custom tab colors, aliases, close buttons, `+` new tab,
//! right-click context menus, tab width modes, multi-row wrapping, and drop highlighting.
//!
//! The geometry of the strip is *not* delegated to the widget tree: it is computed
//! analytically in [`crate::state::layout::tab_strip_layout`] so that the rendered
//! tabs and the drag-and-drop hit-testing always agree (including the multi-row
//! mode, where the bar is taller than one row).

use iced::widget::{button, column, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Length};
use rc_core::{PaneId, TabLockMode};

use crate::app::App;
use crate::message::Message;
use crate::state::{
    layout, localized_tab_title, ContextMenuKind, DropTarget, GestureState, Point2, UiAction,
};
use crate::theme::{self, Palette};

pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pane_active = app.state.model.active == pane;
    let tabs = app.state.pane(pane).tabs.tabs();
    let active_idx = app.state.pane(pane).tabs.active_index();
    let pal = Palette::for_mode(app.state.config.theme);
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

    // Group the analytic slots by row so that the rendered strip matches the
    // hit-testing geometry exactly.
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
        let mut items: Vec<Element<'_, Message>> = Vec::with_capacity(row_items.len());
        for (i, w) in row_items.iter().copied() {
            let tab = &tabs[i];
            let lock = match tab.lock_mode {
                TabLockMode::Unlocked => "",
                TabLockMode::Locked => "🔒 ",
                TabLockMode::LockedAllowDirChange => "🔓 ",
            };
            let title = localized_tab_title(tab, locale);
            let is_active = i == active_idx;
            let drop_hl = hover_drop_tab == Some(i);
            let accent_dot = theme::tab_color(tab.color);

            let mut inner = row![].spacing(4).align_y(Alignment::Center);
            if let Some(c) = accent_dot {
                inner = inner.push(text("●").size(9).color(c));
            }
            inner = inner.push(
                text(format!("{lock}{title}"))
                    .size(12)
                    .wrapping(text::Wrapping::None)
                    .width(Length::Shrink),
            );
            if tabs.len() > 1 && !tab.lock_mode.is_locked() {
                inner = inner.push(
                    button(text("×").size(11).color(pal.text_muted))
                        .padding([0, 3])
                        .style(theme::menu_item_button)
                        .on_press(Message::Action(UiAction::RequestCloseTab {
                            pane,
                            index: i,
                        })),
                );
            }

            let chip = container(inner)
                .padding([3, 8])
                .width(Length::Fixed(w))
                .height(Length::Fixed(layout::TAB_CHIP_HEIGHT))
                .style(move |t| theme::tab(t, is_active, pane_active, drop_hl));

            items.push(
                mouse_area(chip)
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
        }

        // The `+` button always terminates the last row.
        if r + 1 == rows.len() {
            items.push(
                button(text("+").size(12))
                    .padding([2, 7])
                    .style(theme::flat_button)
                    .on_press(Message::Action(UiAction::NewTab(pane)))
                    .into(),
            );
        }

        row_elements.push(
            row(items)
                .spacing(layout::TAB_GAP)
                .align_y(Alignment::Center)
                .into(),
        );
    }

    let body: Element<'_, Message> = if multi_row {
        column(row_elements).spacing(layout::TAB_ROW_SPACING).into()
    } else {
        let single = row_elements
            .into_iter()
            .next()
            .unwrap_or_else(|| row![].into());
        scrollable(single)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(2).scroller_width(2),
            ))
            .width(Length::Fill)
            .into()
    };

    container(body)
        .padding([layout::TAB_BAR_PADDING_Y, layout::TAB_BAR_PADDING_X])
        .width(Length::Fill)
        .style(theme::bar)
        .into()
}
