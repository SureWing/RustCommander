//! View layer: pure functions `&App -> Element<Message>`. No state mutation here.

pub mod file_list;
pub mod modals;
pub mod pane;
pub mod status_bar;
pub mod tab_bar;
pub mod toolbar;

use iced::widget::{column, container, row, rule, stack};
use iced::{Element, Length};
use rc_core::{PaneId, SplitLayout};

use crate::app::App;
use crate::message::Message;

pub fn root(app: &App) -> Element<'_, Message> {
    let panes: Element<'_, Message> = match app.state.model.split {
        SplitLayout::Vertical => row![
            pane::view(app, PaneId::Left),
            rule::vertical(1),
            pane::view(app, PaneId::Right),
        ]
        .height(Length::Fill)
        .into(),
        SplitLayout::Horizontal => column![
            pane::view(app, PaneId::Left),
            rule::horizontal(1),
            pane::view(app, PaneId::Right),
        ]
        .height(Length::Fill)
        .into(),
        SplitLayout::Single => pane::view(app, app.state.model.active),
    };

    let base = column![toolbar::view(app), panes, status_bar::view(app)]
        .width(Length::Fill)
        .height(Length::Fill);

    match modals::view(app) {
        Some(overlay) => stack![base, overlay].into(),
        None => container(base).into(),
    }
}
