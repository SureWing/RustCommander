//! View layer: pure functions `&App -> Element<Message>`. No state mutation or I/O.
//!
//! Root stack ordering (ARCHITECTURE.md §6.4):
//!   base -> gesture_layer? -> toast? -> modal_layer?

pub mod address_bar;
pub mod file_list;
pub mod modals;
pub mod pane;
pub mod sidebar;
pub mod status_bar;
pub mod tab_bar;
pub mod toast;
pub mod toolbar;

use iced::widget::{column, container, row, rule, stack};
use iced::{Element, Length};
use rc_core::{PaneId, SplitLayout};

use crate::app::App;
use crate::message::Message;
use crate::widgets::gesture_layer;

pub fn root(app: &App) -> Element<'_, Message> {
    let panes: Element<'_, Message> = match app.state.model.split {
        SplitLayout::Vertical => row![
            container(pane::view(app, PaneId::Left))
                .width(Length::FillPortion(
                    ((app.state.config.split_ratio * 100.0).round() as u16).clamp(15, 85)
                ))
                .height(Length::Fill),
            rule::vertical(1),
            container(pane::view(app, PaneId::Right))
                .width(Length::FillPortion(
                    (((1.0 - app.state.config.split_ratio) * 100.0).round() as u16).clamp(15, 85)
                ))
                .height(Length::Fill),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into(),
        SplitLayout::Horizontal => column![
            container(pane::view(app, PaneId::Left))
                .width(Length::Fill)
                .height(Length::FillPortion(50)),
            rule::horizontal(1),
            container(pane::view(app, PaneId::Right))
                .width(Length::Fill)
                .height(Length::FillPortion(50)),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into(),
        SplitLayout::Single => pane::view(app, app.state.model.active),
    };

    let middle: Element<'_, Message> = if app.state.config.show_sidebar {
        row![sidebar::view(app), panes]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
    } else {
        panes
    };

    let base = column![toolbar::view(app), middle, status_bar::view(app)]
        .width(Length::Fill)
        .height(Length::Fill);

    let mut layers: Vec<Element<'_, Message>> = vec![base.into()];
    if let Some(gl) = gesture_layer::view(app) {
        layers.push(gl);
    }
    if let Some(t) = toast::view(app) {
        layers.push(t);
    }
    if let Some(m) = modals::view(app) {
        layers.push(m);
    }
    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
