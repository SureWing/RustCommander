//! View layer: pure functions `&App -> Element<Message>`. No state mutation or I/O.
//!
//! Root stack ordering (ARCHITECTURE.md §6.4):
//!   base -> toast? -> gesture_layer? -> modal_layer?
//! (`gesture_layer` sits ABOVE `toast` so the toast close button cannot interrupt drags.)

pub mod address_bar;
pub mod file_list;
pub mod modals;
pub mod pane;
pub mod sidebar;
pub mod status_bar;
pub mod tab_bar;
pub mod toast;
pub mod toolbar;

use iced::mouse::Interaction;
use iced::widget::{column, container, mouse_area, row, rule, stack};
use iced::{alignment, Element, Length};
use rc_core::{PaneId, SplitLayout};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::widgets::gesture_layer;

pub fn root(app: &App) -> Element<'_, Message> {
    let ratio = if app.state.config.split_ratio.is_finite() {
        app.state.config.split_ratio
    } else {
        0.5
    };
    let first_portion = ((ratio * 100.0).round() as u16).clamp(20, 80);
    let second_portion = (100u16.saturating_sub(first_portion)).clamp(20, 80);

    let panes: Element<'_, Message> = match app.state.model.split {
        SplitLayout::Vertical => {
            let divider = mouse_area(
                container(rule::vertical(1))
                    .width(5)
                    .height(Length::Fill)
                    .align_x(alignment::Horizontal::Center),
            )
            .interaction(Interaction::ResizingHorizontally)
            .on_press(Message::Action(UiAction::GestureStartSplitResize {
                origin_x: 0.0,
                origin_y: 0.0,
            }));
            row![
                container(pane::view(app, PaneId::Left))
                    .width(Length::FillPortion(first_portion))
                    .height(Length::Fill),
                divider,
                container(pane::view(app, PaneId::Right))
                    .width(Length::FillPortion(second_portion))
                    .height(Length::Fill),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
        SplitLayout::Horizontal => {
            let divider = mouse_area(
                container(rule::horizontal(1))
                    .width(Length::Fill)
                    .height(5)
                    .align_y(alignment::Vertical::Center),
            )
            .interaction(Interaction::ResizingVertically)
            .on_press(Message::Action(UiAction::GestureStartSplitResize {
                origin_x: 0.0,
                origin_y: 0.0,
            }));
            column![
                container(pane::view(app, PaneId::Left))
                    .width(Length::Fill)
                    .height(Length::FillPortion(first_portion)),
                divider,
                container(pane::view(app, PaneId::Right))
                    .width(Length::Fill)
                    .height(Length::FillPortion(second_portion)),
            ]
            .width(Length::Fill)
            .height(Length::Fill)
            .into()
        }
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
    if let Some(t) = toast::view(app) {
        layers.push(t);
    }
    if let Some(gl) = gesture_layer::view(app) {
        layers.push(gl);
    }
    if let Some(m) = modals::view(app) {
        layers.push(m);
    }
    stack(layers)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}
