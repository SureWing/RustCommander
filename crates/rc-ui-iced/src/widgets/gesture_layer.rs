//! Full-window pointer capture & visual overlay inserted above panes and toast while a
//! gesture (drag, marquee, tab drag, split resize, column resize/reorder) is active.
//!
//! Move and release events are dispatched solely by `subscriptions.rs` (single source of
//! truth using live cursor coordinates and modifiers) so they never double-fire.

use iced::mouse::Interaction;
use iced::widget::{container, mouse_area, stack};
use iced::{Element, Length};

use crate::app::App;
use crate::message::Message;
use crate::state::GestureState;

use super::{drag_ghost, marquee};

pub fn view(app: &App) -> Option<Element<'_, Message>> {
    if !app.state.gesture.is_capturing() {
        return None;
    }
    let locale = app.state.locale();
    let interaction = match &app.state.gesture {
        GestureState::ResizingSplit { .. } => match app.state.model.split {
            rc_core::SplitLayout::Horizontal => Interaction::ResizingVertically,
            _ => Interaction::ResizingHorizontally,
        },
        GestureState::ResizingColumn { .. } => Interaction::ResizingHorizontally,
        GestureState::Marquee { .. } => Interaction::Crosshair,
        _ => Interaction::Grabbing,
    };

    let overlay: Element<'_, Message> = match &app.state.gesture {
        GestureState::Marquee {
            origin, current, ..
        } => marquee::view(*origin, *current),
        GestureState::Dragging {
            sources,
            current,
            intent,
            ..
        } => drag_ghost::file_drag_ghost(*current, sources.len(), intent, locale),
        GestureState::DraggingTab { current, label, .. } => {
            drag_ghost::tab_drag_ghost(*current, label.clone())
        }
        _ => container("")
            .width(Length::Fill)
            .height(Length::Fill)
            .into(),
    };

    let capture = mouse_area(container(overlay).width(Length::Fill).height(Length::Fill))
        .interaction(interaction);

    Some(stack![capture].into())
}
