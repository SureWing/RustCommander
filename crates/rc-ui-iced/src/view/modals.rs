//! Modal overlay rendering. One file per modal once they grow (modals/rename.rs, ...).
//!
//! Every modal is wrapped in `opaque(...)` so clicks/right-clicks can never leak to the
//! panes underneath — the v0.2.x "click-through cancels transfer" bug class.

use iced::widget::{button, center, column, container, mouse_area, opaque, text};
use iced::Element;

use crate::app::App;
use crate::message::Message;
use crate::state::{ModalState, UiAction};
use crate::theme;

pub fn view(app: &App) -> Option<Element<'_, Message>> {
    let card: Element<'_, Message> = match &app.state.modal {
        ModalState::None => return None,
        ModalState::Message { title, body } => column![
            text(title.clone()).size(16),
            text(body.clone()),
            button("确定").on_press(Message::Action(UiAction::CloseModal)),
        ]
        .spacing(10)
        .into(),
    };

    let card = container(card)
        .padding(16)
        .max_width(520)
        .style(theme::modal_card);
    // Swallow clicks on the card itself so they don't reach the backdrop handler.
    let card = mouse_area(card).on_press(Message::Action(UiAction::ActivatePane(
        app.state.model.active,
    )));
    Some(opaque(
        mouse_area(center(card).style(theme::modal_backdrop))
            .on_press(Message::Action(UiAction::CloseModal)),
    ))
}
