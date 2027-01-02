//! 1:1 GPUI replica sidebar: drives list + hotlist quick jumps with Lucide SVG icons.

use iced::widget::{button, column, container, row, scrollable, space, text};
use iced::{Alignment, Element, Length};
use rc_core::{t, TextKey};
use rc_vfs::VfsPath;

use crate::app::App;
use crate::message::Message;
use crate::state::layout::SIDEBAR_WIDTH;
use crate::state::UiAction;
use crate::theme::{self, Palette};
use crate::widgets::icon::{svg_icon, IconName};

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let active = app.state.model.active;
    let pal = Palette::for_mode(app.state.config.theme);
    let ui_fs = app.state.config.ui_font_size;

    let mut items = column![].spacing(3).width(Length::Fill);

    items = items.push(
        container(
            text(t(locale, TextKey::DrivesSection))
                .size((ui_fs - 1.0).max(10.0))
                .color(pal.text_muted),
        )
        .padding([0, 4]),
    );
    for d in &app.state.drives {
        items = items.push(
            button(
                row![
                    svg_icon(IconName::HardDrive, ui_fs, pal.text_secondary),
                    text(d.label.clone())
                        .size(ui_fs)
                        .color(pal.text_primary)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([3, 6])
            .style(theme::gpui_sidebar_item)
            .on_press(Message::Action(UiAction::NavigatePane {
                pane: active,
                path: VfsPath::Local(d.path.clone()),
            })),
        );
    }

    items = items.push(space().height(8));
    items = items.push(
        container(
            text(t(locale, TextKey::HotlistSection))
                .size((ui_fs - 1.0).max(10.0))
                .color(pal.text_muted),
        )
        .padding([0, 4]),
    );
    for (i, item) in app.state.hotlist.items.iter().enumerate() {
        items = items.push(
            button(
                row![
                    svg_icon(IconName::Folder, ui_fs, pal.folder_icon),
                    text(item.title.clone())
                        .size(ui_fs)
                        .color(pal.text_primary)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .width(Length::Fill)
            .padding([3, 6])
            .style(theme::gpui_sidebar_item)
            .on_press(Message::Action(UiAction::JumpHotlistItem(i))),
        );
    }

    row![
        container(scrollable(items).height(Length::Fill))
            .padding(6)
            .width(Length::Fixed(SIDEBAR_WIDTH - 1.0))
            .height(Length::Fill)
            .style(theme::sidebar),
        container("")
            .width(1)
            .height(Length::Fill)
            .style(theme::hairline),
    ]
    .height(Length::Fill)
    .into()
}
