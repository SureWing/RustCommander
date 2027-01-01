//! Optional left sidebar: drives list + hotlist quick jumps.

use iced::widget::{button, column, container, row, rule, scrollable, text};
use iced::{Alignment, Element, Length};
use rc_core::{t, TextKey};
use rc_vfs::VfsPath;

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme::{self, Palette};

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let active = app.state.model.active;
    let pal = Palette::for_mode(app.state.config.theme);

    let mut items = column![].spacing(3).width(Length::Fill);

    items = items.push(
        text(t(locale, TextKey::DrivesSection))
            .size(11)
            .color(pal.text_muted),
    );
    items = items.push(
        button(text(format!("💻 {}", t(locale, TextKey::ThisPc))).size(12))
            .width(Length::Fill)
            .padding([3, 6])
            .style(theme::menu_item_button)
            .on_press(Message::Action(UiAction::NavigatePane {
                pane: active,
                path: VfsPath::Drives,
            })),
    );
    for d in &app.state.drives {
        let free_str = d
            .free_bytes
            .map(super::file_list::format_size)
            .unwrap_or_default();
        let label = if free_str.is_empty() {
            d.label.clone()
        } else {
            format!("{} ({free_str})", d.label)
        };
        items = items.push(
            button(text(label).size(12).wrapping(text::Wrapping::None))
                .width(Length::Fill)
                .padding([3, 6])
                .style(theme::menu_item_button)
                .on_press(Message::Action(UiAction::NavigatePane {
                    pane: active,
                    path: VfsPath::Local(d.path.clone()),
                })),
        );
    }

    items = items.push(rule::horizontal(1));
    items = items.push(
        row![
            text(t(locale, TextKey::HotlistSection))
                .size(11)
                .color(pal.text_muted)
                .width(Length::Fill),
            button(text("+").size(11))
                .padding([0, 5])
                .style(theme::flat_button)
                .on_press(Message::Action(UiAction::AddCurrentToHotlist(active))),
        ]
        .align_y(Alignment::Center),
    );

    if app.state.hotlist.items.is_empty() {
        items = items.push(text("—").size(11).color(pal.text_muted));
    } else {
        for (i, item) in app.state.hotlist.items.iter().enumerate() {
            items = items.push(
                button(
                    text(format!("★ {}", item.title))
                        .size(12)
                        .wrapping(text::Wrapping::None),
                )
                .width(Length::Fill)
                .padding([3, 6])
                .style(theme::menu_item_button)
                .on_press(Message::Action(UiAction::JumpHotlistItem(i))),
            );
        }
    }

    container(scrollable(items).height(Length::Fill))
        .padding(6)
        .width(190)
        .height(Length::Fill)
        .style(theme::sidebar)
        .into()
}
