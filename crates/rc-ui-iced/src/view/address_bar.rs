//! Clickable breadcrumb path bar with collapsed segments, Windows Prefix+RootDir
//! merging, drives shortcut, and edit button.

use std::path::Component;

use iced::widget::{button, container, row, scrollable, text};
use iced::{Alignment, Element, Length};
use rc_core::{collapse_breadcrumb_segments, t, PaneId, TextKey};
use rc_vfs::VfsPath;

use crate::app::App;
use crate::message::Message;
use crate::state::layout::ADDRESS_BAR_HEIGHT;
use crate::state::UiAction;
use crate::theme::{self, Palette};

pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let current = app.state.pane(pane).current_path();

    let mut bar_row = row![].spacing(2).align_y(Alignment::Center);

    // Quick "This PC" / Drives button
    bar_row = bar_row.push(
        button(text("💻").size(12))
            .padding([2, 5])
            .style(theme::flat_button)
            .on_press(Message::Action(UiAction::NavigatePane {
                pane,
                path: VfsPath::Drives,
            })),
    );

    match current {
        VfsPath::Drives => {
            bar_row = bar_row.push(
                text(t(locale, TextKey::ThisPc))
                    .size(12)
                    .color(pal.text_primary),
            );
        }
        VfsPath::VirtualList { title, .. } => {
            bar_row = bar_row.push(
                text(format!("🔍 {title}"))
                    .size(12)
                    .color(pal.accent)
                    .wrapping(text::Wrapping::None),
            );
        }
        VfsPath::Local(path) => {
            let mut segments: Vec<(String, std::path::PathBuf)> = Vec::new();
            let mut acc = std::path::PathBuf::new();
            let mut comps = path.components().peekable();
            while let Some(comp) = comps.next() {
                match comp {
                    // On Windows, merge `Prefix("C:")` + `RootDir("\\")` into a single `C:\` segment
                    // so clicking the drive root never navigates to relative `C:`.
                    Component::Prefix(p) => {
                        acc.push(p.as_os_str());
                        let mut label = p.as_os_str().to_string_lossy().into_owned();
                        if let Some(Component::RootDir) = comps.peek() {
                            if let Some(root) = comps.next() {
                                acc.push(root.as_os_str());
                                label.push_str(&root.as_os_str().to_string_lossy());
                            }
                        }
                        segments.push((label, acc.clone()));
                    }
                    other => {
                        acc.push(other.as_os_str());
                        let label = other.as_os_str().to_string_lossy().into_owned();
                        let label = if label.is_empty() { "/".into() } else { label };
                        segments.push((label, acc.clone()));
                    }
                }
            }

            let (ellipsis_target, visible_segs) = collapse_breadcrumb_segments(&segments, 6);
            // Render root segment FIRST, then `…` (when collapsed), then remaining tail segments.
            let mut seg_iter = visible_segs.into_iter();
            if let Some((root_label, root_target)) = seg_iter.next() {
                bar_row = bar_row.push(
                    button(text(root_label).size(12).wrapping(text::Wrapping::None))
                        .padding([2, 5])
                        .style(theme::menu_item_button)
                        .on_press(Message::Action(UiAction::NavigatePane {
                            pane,
                            path: VfsPath::Local(root_target),
                        })),
                );
            }
            if let Some(parent_path) = ellipsis_target {
                bar_row = bar_row.push(text("›").size(11).color(pal.text_muted));
                bar_row = bar_row.push(
                    button(text("…").size(12).color(pal.text_muted))
                        .padding([2, 5])
                        .style(theme::menu_item_button)
                        .on_press(Message::Action(UiAction::NavigatePane {
                            pane,
                            path: VfsPath::Local(parent_path),
                        })),
                );
            }
            for (label, target) in seg_iter {
                bar_row = bar_row.push(text("›").size(11).color(pal.text_muted));
                bar_row = bar_row.push(
                    button(text(label).size(12).wrapping(text::Wrapping::None))
                        .padding([2, 5])
                        .style(theme::menu_item_button)
                        .on_press(Message::Action(UiAction::NavigatePane {
                            pane,
                            path: VfsPath::Local(target),
                        })),
                );
            }
        }
    }

    // The scroller is the only `Fill` child, so it absorbs the remaining width and
    // pushes the three trailing buttons to the right edge. A second `Fill` spacer
    // here used to steal ~50% of the bar.
    let left_scroll = scrollable(bar_row)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(2).scroller_width(2),
        ))
        .width(Length::Fill)
        .height(Length::Fixed(22.0));

    let edit_btn = button(text("✎").size(12))
        .padding([2, 6])
        .style(theme::flat_button)
        .on_press(Message::Action(UiAction::OpenAddressBar(pane)));

    let copy_btn = button(text("📋").size(11))
        .padding([2, 5])
        .style(theme::flat_button)
        .on_press(Message::Action(UiAction::CopyCurrentPath(pane)));

    let term_btn = button(text(">_").size(11))
        .padding([2, 5])
        .style(theme::flat_button)
        .on_press(Message::Action(UiAction::OpenTerminalAt(pane)));

    container(
        row![left_scroll, term_btn, copy_btn, edit_btn]
            .spacing(3)
            .align_y(Alignment::Center),
    )
    .padding([3, 5])
    .width(Length::Fill)
    .height(Length::Fixed(ADDRESS_BAR_HEIGHT))
    .style(theme::panel_box)
    .into()
}
