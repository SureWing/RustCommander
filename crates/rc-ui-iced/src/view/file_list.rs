use iced::widget::{column, container, mouse_area, row, scrollable, space, text, Id};
use iced::{Alignment, Element, Length};
use rc_core::PaneId;
use rc_vfs::FileEntry;

use crate::app::{pane_slot, App};
use crate::message::{Message, ViewEvent};
use crate::state::UiAction;
use crate::theme::{self, RowKind};
use crate::widgets::virtual_list::visible_range;

const SIZE_COL: f32 = 90.0;
const DATE_COL: f32 = 150.0;

pub fn scroll_id(pane: PaneId) -> Id {
    match pane {
        PaneId::Left => Id::new("rc-file-list-left"),
        PaneId::Right => Id::new("rc-file-list-right"),
    }
}

/// Virtualized file list.
/// TODO(M2): marquee selection, Ctrl/Shift click, hover, icons (native + fallback),
///           configurable columns, column sort by header click, quick filter row.
pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let state = app.state.pane(pane);
    let pane_active = app.state.model.active == pane;
    let row_h = app.state.config.row_height.max(16.0);
    let vp = app.viewports[pane_slot(pane)];

    let header = container(
        row![
            text("名称").width(Length::Fill),
            text("大小").width(SIZE_COL),
            text("修改时间").width(DATE_COL),
        ]
        .spacing(6)
        .padding([0, 6]),
    )
    .style(theme::bar)
    .width(Length::Fill);

    if let Some(err) = &state.last_error {
        return column![header, container(text(err.clone())).padding(12)].into();
    }

    let total = state.visible_len();
    let range = visible_range(total, row_h, vp.offset_y, vp.height);
    let top = range.start as f32 * row_h;
    let bottom = (total - range.end) as f32 * row_h;

    let rows = state
        .visible_entries()
        .enumerate()
        .skip(range.start)
        .take(range.len())
        .map(|(index, entry)| {
            let selected = state.selected_paths.contains(&entry.path);
            let is_cursor = index == state.cursor_index;
            let kind = match (is_cursor, selected) {
                (true, true) => RowKind::CursorSelected,
                (true, false) => RowKind::Cursor,
                (false, true) => RowKind::Selected,
                (false, false) => RowKind::Normal,
            };
            file_row(entry, row_h, kind, pane_active)
                .on_press(Message::Action(UiAction::SetCursor { pane, index }))
                .on_double_click(Message::Action(UiAction::OpenEntry { pane, index }))
                .into()
        });

    let list = column![space().height(top)]
        .extend(rows)
        .push(space().height(bottom))
        .width(Length::Fill);

    let scroller = scrollable(list)
        .id(scroll_id(pane))
        .height(Length::Fill)
        .width(Length::Fill)
        .on_scroll(move |viewport| {
            Message::View(ViewEvent::ListScrolled {
                pane,
                offset_y: viewport.absolute_offset().y,
                viewport_height: viewport.bounds().height,
            })
        });

    // Directory Opus behaviour: double-click on blank space goes to the parent folder.
    // Rows capture their own clicks, so only genuinely empty space reaches this handler.
    let blank_area = mouse_area(scroller)
        .on_press(Message::Action(UiAction::ActivatePane(pane)))
        .on_double_click(Message::Action(UiAction::GoUp(pane)));

    column![header, blank_area]
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
}

fn file_row(
    entry: &FileEntry,
    row_h: f32,
    kind: RowKind,
    pane_active: bool,
) -> iced::widget::MouseArea<'_, Message> {
    let name = if entry.is_dir() {
        format!("[{}]", entry.name)
    } else {
        entry.name.clone()
    };
    let size = if entry.is_dir() {
        "<DIR>".to_string()
    } else {
        format_size(entry.size)
    };
    let modified = rc_platform::format_system_time_local(entry.modified);

    mouse_area(
        container(
            row![
                text(name)
                    .width(Length::Fill)
                    .wrapping(text::Wrapping::None),
                text(size).width(SIZE_COL),
                text(modified).width(DATE_COL),
            ]
            .spacing(6)
            .align_y(Alignment::Center),
        )
        .padding([0, 6])
        .height(row_h)
        .width(Length::Fill)
        .align_y(Alignment::Center)
        .style(move |t| theme::row(t, kind, pane_active)),
    )
}

pub fn format_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u < UNITS.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    if u == 0 {
        format!("{bytes} B")
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}
