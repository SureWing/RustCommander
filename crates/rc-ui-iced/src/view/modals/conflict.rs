use iced::widget::{button, checkbox, column, container, row, rule, space, text};
use iced::{Alignment, Element, Length};
use rc_core::{t, ConflictChoice, ConflictInfo, TextKey};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme::{self, Palette};
use crate::view::file_list::format_size;

pub fn view<'a>(app: &App, info: &ConflictInfo, apply_to_all: bool) -> Element<'a, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);

    let src_mod = rc_platform::format_system_time_local(info.src_modified);
    let dst_mod = rc_platform::format_system_time_local(info.dst_modified);

    let info_box = |label: &str, path: &std::path::Path, size: u64, modified: &str| {
        container(
            column![
                text(label.to_string()).size(11).color(pal.text_muted),
                text(path.to_string_lossy().into_owned()).size(12),
                text(format!("{} · {modified}", format_size(size)))
                    .size(11)
                    .color(pal.text_secondary),
            ]
            .spacing(2),
        )
        .padding(8)
        .width(Length::Fill)
        .style(theme::panel_box)
    };

    let choice_btn = |label: &'static str, choice: ConflictChoice, primary: bool| {
        let style = if primary {
            theme::primary_button
        } else if choice == ConflictChoice::Cancel {
            theme::danger_button
        } else {
            theme::flat_button
        };
        button(text(label).size(12))
            .padding([6, 12])
            .style(style)
            .on_press(Message::Action(UiAction::ConflictChoose(choice)))
    };

    column![
        text(t(locale, TextKey::ConflictTitle))
            .size(16)
            .color(pal.warning),
        rule::horizontal(1),
        info_box("Source", &info.source, info.src_size, &src_mod),
        info_box("Destination", &info.destination, info.dst_size, &dst_mod),
        checkbox(apply_to_all)
            .label(t(locale, TextKey::ApplyToAll))
            .on_toggle(|_| Message::Action(UiAction::ConflictToggleApplyAll)),
        row![
            choice_btn(
                t(locale, TextKey::Overwrite),
                ConflictChoice::Overwrite,
                true
            ),
            choice_btn(
                t(locale, TextKey::OverwriteIfNewer),
                ConflictChoice::OverwriteIfNewer,
                false
            ),
            choice_btn(
                t(locale, TextKey::AutoRename),
                ConflictChoice::AutoRename,
                false
            ),
            choice_btn(t(locale, TextKey::Skip), ConflictChoice::Skip, false),
            space::horizontal(),
            choice_btn(t(locale, TextKey::Cancel), ConflictChoice::Cancel, false),
        ]
        .spacing(6)
        .align_y(Alignment::Center),
    ]
    .spacing(12)
    .into()
}
