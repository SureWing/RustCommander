//! Full-window pointer capture layer inserted at the top of `stack!` while a gesture
//! (drag, marquee, tab drag, split resize, column resize/reorder) is active.
//!
//! Declares a non-`None` mouse interaction so underlying panes receive
//! `Cursor::Levitating` and cannot steal hover or clicks (ARCHITECTURE.md §2.1 #4).

use iced::mouse::Interaction;
use iced::widget::{container, mouse_area, stack};
use iced::{Element, Length};
use rc_core::DragModifiers;

use crate::app::App;
use crate::message::Message;
use crate::state::{GestureState, Point2, UiAction};

use super::{drag_ghost, marquee};

pub fn view(app: &App) -> Option<Element<'_, Message>> {
    if !app.state.gesture.is_capturing() {
        return None;
    }
    let locale = app.state.locale();
    let interaction = match &app.state.gesture {
        GestureState::ResizingSplit { .. } | GestureState::ResizingColumn { .. } => {
            Interaction::ResizingHorizontally
        }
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

    let cur_mods = DragModifiers {
        shift: app.current_modifiers.shift(),
        ctrl: app.current_modifiers.command(),
    };

    let capture = mouse_area(container(overlay).width(Length::Fill).height(Length::Fill))
        .interaction(interaction)
        .on_move(move |pt| {
            Message::Action(UiAction::GestureMove {
                position: Point2::new(pt.x, pt.y),
                content_y: None,
                modifiers: cur_mods,
            })
        })
        .on_release(Message::Action(UiAction::GestureRelease {
            position: match &app.state.gesture {
                GestureState::Dragging { current, .. }
                | GestureState::Marquee { current, .. }
                | GestureState::DraggingTab { current, .. } => *current,
                _ => Point2::new(0.0, 0.0),
            },
            modifiers: cur_mods,
        }))
        .on_right_release(Message::Action(UiAction::GestureRelease {
            position: match &app.state.gesture {
                GestureState::Dragging { current, .. } => *current,
                _ => Point2::new(0.0, 0.0),
            },
            modifiers: cur_mods,
        }));

    Some(stack![capture].into())
}
