//! 1:1 GPUI replica toast notification overlay (`bg_panel`, colored border, Lucide icon, click to dismiss).

use iced::widget::{bottom_right, container, mouse_area, row, text};
use iced::{Alignment, Element, Padding};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme::{self, Palette};
use crate::widgets::icon::{svg_icon, IconName};

pub fn view(app: &App) -> Option<Element<'_, Message>> {
    let toast = app.state.toast.as_ref()?;
    let pal = Palette::for_mode(app.state.config.theme);
    let ui_fs = app.state.config.ui_font_size;
    let is_error = toast.is_error;
    let (icon_name, icon_col) = if is_error {
        (IconName::Info, pal.danger)
    } else {
        (IconName::Check, pal.success)
    };
    let card = mouse_area(
        container(
            row![
                svg_icon(icon_name, 14.0, icon_col),
                text(toast.message.clone())
                    .size((ui_fs - 0.5).max(11.0))
                    .color(pal.text_primary),
            ]
            .spacing(8)
            .align_y(Alignment::Center),
        )
        .padding([8, 12])
        .max_width(420.0)
        .style(move |t| theme::toast_card(t, is_error)),
    )
    .on_press(Message::Action(UiAction::DismissToast));

    Some(
        bottom_right(container(card).padding(Padding {
            top: 0.0,
            right: 14.0,
            bottom: (ui_fs + 24.0).max(36.0),
            left: 0.0,
        }))
        .into(),
    )
}
