use iced::widget::{column, container, mouse_area, text};
use iced::{Element, Length};
use rc_core::PaneId;

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme;

use super::{file_list, tab_bar};

/// One file panel: tab strip, path bar, file list.
pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let state = app.state.pane(pane);
    let active = app.state.model.active == pane;

    let path_bar = container(text(state.current_path().display_path()).size(13))
        .padding([3, 6])
        .width(Length::Fill)
        .style(theme::bar);
    // TODO(M2): clickable breadcrumb segments (rc_core::collapse_breadcrumb_segments),
    //           drop targets, address-bar edit mode.

    let content = column![
        tab_bar::view(app, pane),
        path_bar,
        file_list::view(app, pane)
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    // Any click inside the pane focuses it; rows capture their own clicks first.
    mouse_area(
        container(content)
            .width(Length::Fill)
            .height(Length::Fill)
            .style(move |t| theme::pane_frame(t, active)),
    )
    .on_press(Message::Action(UiAction::ActivatePane(pane)))
    .into()
}
