//! Bottom-right toast notification overlay.

use iced::widget::{bottom_right, button, container, row, text};
use iced::{Alignment, Element, Padding};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme;

pub fn view(app: &App) -> Option<Element<'_, Message>> {
    let toast = app.state.toast.as_ref()?;
    let is_error = toast.is_error;
    let card = container(
        row![
            text(toast.message.clone()).size(12),
            button(text("×").size(12))
                .padding([0, 4])
                .style(theme::menu_item_button)
                .on_press(Message::Action(UiAction::DismissToast)),
        ]
        .spacing(8)
        .align_y(Alignment::Center),
    )
    .padding([8, 12])
    .max_width(420.0)
    .style(move |t| theme::toast_card(t, is_error));

    Some(
        bottom_right(container(card).padding(Padding {
            top: 0.0,
            right: 16.0,
            bottom: 34.0,
            left: 0.0,
        }))
        .into(),
    )
}
