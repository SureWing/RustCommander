//! 1:1 GPUI replica breadcrumb address bar: per-pane Back/Forward/Up SVG buttons,
//! `This PC` root with HardDrive icon, `>` separated segments, clickable blank space
//! to open text editor, and trailing Copy Path / Terminal buttons.

use iced::widget::{button, column, container, mouse_area, row, scrollable, text};
use iced::{Alignment, Element, Length};
use rc_core::{breadcrumb_segments, collapse_breadcrumb_segments, t, PaneId, TextKey};
use rc_vfs::VfsPath;

use crate::app::App;
use crate::message::Message;
use crate::state::layout::ADDRESS_BAR_HEIGHT;
use crate::state::UiAction;
use crate::theme::{self, Palette};
use crate::widgets::icon::{svg_icon, IconName};

pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let ui_fs = app.state.config.ui_font_size;
    let nav_icon_sz = ui_fs.max(12.0);
    let pane_active = app.state.model.active == pane;
    let p_state = app.state.pane(pane);
    let current = p_state.current_path();
    let can_back = p_state.tabs.can_go_back();
    let can_fwd = p_state.tabs.can_go_forward();
    let is_drives = matches!(current, VfsPath::Drives);

    let nav_btn = |icon: IconName, enabled: bool, action: UiAction| -> Element<'_, Message> {
        let color = if enabled {
            pal.text_primary
        } else {
            pal.text_muted
        };
        let mut b = button(svg_icon(icon, nav_icon_sz, color))
            .padding(3)
            .style(theme::gpui_ghost_button);
        if enabled {
            b = b.on_press(Message::Action(action));
        }
        b.into()
    };

    let mut bar_row = row![
        nav_btn(IconName::ArrowLeft, can_back, UiAction::GoBack(pane)),
        nav_btn(IconName::ArrowRight, can_fwd, UiAction::GoForward(pane)),
        nav_btn(IconName::ArrowUp, !is_drives, UiAction::GoUp(pane)),
        button(
            row![
                svg_icon(
                    IconName::HardDrive,
                    ui_fs.max(11.0),
                    if is_drives {
                        pal.accent
                    } else {
                        pal.text_secondary
                    },
                ),
                text(t(locale, TextKey::ThisPc))
                    .size(ui_fs)
                    .color(if is_drives {
                        pal.accent
                    } else {
                        pal.text_primary
                    })
                    .wrapping(text::Wrapping::None),
            ]
            .spacing(4)
            .align_y(Alignment::Center),
        )
        .padding([2, 4])
        .style(theme::gpui_ghost_button)
        .on_press(Message::Action(UiAction::NavigatePane {
            pane,
            path: VfsPath::Drives,
        })),
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    match current {
        VfsPath::Drives => {}
        VfsPath::VirtualList { title, .. } => {
            bar_row = bar_row
                .push(
                    text(">")
                        .size((ui_fs - 1.0).max(10.0))
                        .color(pal.text_muted),
                )
                .push(svg_icon(IconName::Search, ui_fs.max(11.0), pal.accent))
                .push(
                    text(title.clone())
                        .size(ui_fs)
                        .color(pal.accent)
                        .wrapping(text::Wrapping::None),
                );
        }
        VfsPath::Local(path) => {
            let segments: Vec<(String, std::path::PathBuf)> = breadcrumb_segments(path);
            let (ellipsis_target, visible_segs) = collapse_breadcrumb_segments(&segments, 4);
            let mut seg_iter = visible_segs.into_iter();
            if let Some((root_label, root_target)) = seg_iter.next() {
                bar_row = bar_row.push(
                    text(">")
                        .size((ui_fs - 1.0).max(10.0))
                        .color(pal.text_muted),
                );
                bar_row = bar_row.push(
                    button(
                        text(root_label)
                            .size(ui_fs)
                            .color(pal.text_primary)
                            .wrapping(text::Wrapping::None),
                    )
                    .padding([2, 4])
                    .style(theme::gpui_ghost_button)
                    .on_press(Message::Action(UiAction::NavigatePane {
                        pane,
                        path: VfsPath::Local(root_target),
                    })),
                );
            }
            if let Some(parent_path) = ellipsis_target {
                bar_row = bar_row.push(
                    text(">")
                        .size((ui_fs - 1.0).max(10.0))
                        .color(pal.text_muted),
                );
                bar_row = bar_row.push(
                    button(text("…").size(ui_fs).color(pal.text_secondary))
                        .padding([2, 4])
                        .style(theme::gpui_ghost_button)
                        .on_press(Message::Action(UiAction::NavigatePane {
                            pane,
                            path: VfsPath::Local(parent_path),
                        })),
                );
            }
            for (label, target) in seg_iter {
                bar_row = bar_row.push(
                    text(">")
                        .size((ui_fs - 1.0).max(10.0))
                        .color(pal.text_muted),
                );
                bar_row = bar_row.push(
                    button(
                        text(label)
                            .size(ui_fs)
                            .color(pal.text_primary)
                            .wrapping(text::Wrapping::None),
                    )
                    .padding([2, 4])
                    .style(theme::gpui_ghost_button)
                    .on_press(Message::Action(UiAction::NavigatePane {
                        pane,
                        path: VfsPath::Local(target),
                    })),
                );
            }
        }
    }

    let left_scroll = scrollable(bar_row)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::hidden(),
        ))
        .width(Length::Fill)
        .height(Length::Fixed(22.0));

    // Clicking the empty region to the right of breadcrumbs opens the editable address bar (GPUI).
    let term_btn = button(svg_icon(
        IconName::SquareTerminal,
        ui_fs.max(11.0),
        pal.text_secondary,
    ))
    .padding(3)
    .style(theme::gpui_ghost_button)
    .on_press(Message::Action(UiAction::OpenTerminalAt(pane)));

    let copy_btn = button(svg_icon(
        IconName::Clipboard,
        ui_fs.max(11.0),
        pal.text_secondary,
    ))
    .padding(3)
    .style(theme::gpui_ghost_button)
    .on_press(Message::Action(UiAction::CopyCurrentPath(pane)));

    let bar_inner = row![
        mouse_area(left_scroll)
            .interaction(iced::mouse::Interaction::Text)
            .on_press(Message::Action(UiAction::OpenAddressBar(pane))),
        term_btn,
        copy_btn,
    ]
    .spacing(2)
    .align_y(Alignment::Center);

    let bar = container(bar_inner)
        .padding([0, 6])
        .width(Length::Fill)
        .height(Length::Fixed(ADDRESS_BAR_HEIGHT - 1.0))
        .align_y(Alignment::Center)
        .style(move |th| theme::address_bar(th, pane_active));

    column![
        bar,
        container("")
            .width(Length::Fill)
            .height(1)
            .style(theme::hairline),
    ]
    .width(Length::Fill)
    .into()
}
