//! Pane tab strip: lock badges, custom tab colors, aliases, close buttons, `+` new tab,
//! right-click context menus, tab width modes, multi-row wrapping, and drop highlighting.

use iced::widget::{button, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Length};
use rc_core::{PaneId, TabLockMode, TabWidthMode};

use crate::app::App;
use crate::message::Message;
use crate::state::{
    localized_tab_title, ContextMenuKind, DropTarget, GestureState, Point2, UiAction,
};
use crate::theme::{self, Palette};

pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pane_active = app.state.model.active == pane;
    let tabs = app.state.pane(pane).tabs.tabs();
    let active_idx = app.state.pane(pane).tabs.active_index();
    let pal = Palette::for_mode(app.state.config.theme);
    let width_mode = app.state.config.tab_width_mode;
    let fixed_w = app.state.config.tab_fixed_width.clamp(90.0, 320.0);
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

    let items = tabs.iter().enumerate().map(|(i, tab)| {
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
                .width(if width_mode == TabWidthMode::Fixed {
                    Length::Fill
                } else {
                    Length::Shrink
                }),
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

        let mut chip = container(inner)
            .padding([3, 8])
            .style(move |t| theme::tab(t, is_active, pane_active, drop_hl));
        if width_mode == TabWidthMode::Fixed {
            chip = chip.width(fixed_w);
        }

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
            .into()
    });

    let mut strip = row(items).spacing(3).align_y(Alignment::Center);
    strip = strip.push(
        button(text("+").size(12))
            .padding([2, 7])
            .style(theme::flat_button)
            .on_press(Message::Action(UiAction::NewTab(pane))),
    );

    let body: Element<'_, Message> = if multi_row {
        strip.wrap().vertical_spacing(3).into()
    } else {
        scrollable(strip)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::new().width(2).scroller_width(2),
            ))
            .width(Length::Fill)
            .into()
    };

    container(body)
        .padding([3, 4])
        .width(Length::Fill)
        .style(theme::bar)
        .into()
}
