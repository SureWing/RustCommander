//! One file panel: tab strip, breadcrumb address bar, and virtualized file list.

use iced::widget::{column, container, mouse_area};
use iced::{Element, Length};
use rc_core::PaneId;

use crate::app::App;
use crate::message::Message;
use crate::state::{DropTarget, GestureState, UiAction};
use crate::theme;

use super::{address_bar, file_list, tab_bar};

pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let active = app.state.model.active == pane;
    let drop_mode = match &app.state.gesture {
        GestureState::Dragging {
            hover: Some(DropTarget::PaneBlank { pane: hp, .. }),
            intent,
            ..
        } if *hp == pane => Some(!matches!(intent, rc_core::DropIntent::Move(_))),
        _ => None,
    };

    let content = column![
        tab_bar::view(app, pane),
        address_bar::view(app, pane),
        file_list::view(app, pane),
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    mouse_area(
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |t| theme::pane_frame(t, active, drop_mode)),
    )
    .on_press(Message::Action(UiAction::ActivatePane(pane)))
    .into()
}
