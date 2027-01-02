//! Virtualized file list with configurable columns, sort headers, native icons,
//! quick filter bar, cut dimming, hit-test modes, and context menus.

use iced::widget::{
    button, column, container, image, mouse_area, row, scrollable, space, text, Id,
};
use iced::{Alignment, Element, Length};
use rc_core::{
    format_entry_attributes, format_entry_type, t, ColumnKind, HitTestMode, Locale, PaneId,
    SortDirection, SortField, TextKey,
};
use rc_vfs::{FileEntry, VfsPath};

use crate::app::{pane_slot, App};
use crate::message::{Message, ViewEvent};
use crate::state::layout::{COLUMN_GRIP_WIDTH, LIST_HEADER_HEIGHT};
use crate::state::{drive_kind_label, ContextMenuKind, DropTarget, GestureState, Point2, UiAction};
use crate::theme::{self, Palette, RowKind};
use crate::widgets::icon::{entry_icon_name, svg_icon, IconName};
use crate::widgets::virtual_list::visible_range;

pub fn scroll_id(pane: PaneId) -> Id {
    match pane {
        PaneId::Left => Id::new("rc-file-list-left"),
        PaneId::Right => Id::new("rc-file-list-right"),
    }
}

/// Separate scroller for the sticky column header.
///
/// The header must stay visible while the rows scroll vertically, and it must follow
/// the rows horizontally. `iced` 0.14 has no `Element::translate_x`, so the header
/// lives in its own horizontal scroller whose offset is synced programmatically
/// (see `App::update` -> `ViewEvent::ListScrolled`).
pub fn header_scroll_id(pane: PaneId) -> Id {
    match pane {
        PaneId::Left => Id::new("rc-file-header-left"),
        PaneId::Right => Id::new("rc-file-header-right"),
    }
}

pub fn quick_filter_id(pane: PaneId) -> Id {
    match pane {
        PaneId::Left => Id::new("rc-quick-filter-left"),
        PaneId::Right => Id::new("rc-quick-filter-right"),
    }
}

pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let state = app.state.pane(pane);
    let pane_active = app.state.model.active == pane;
    let is_drives = matches!(state.current_path(), VfsPath::Drives);
    let row_h = app.state.config.row_height.max(18.0);
    let list_fs = app.state.config.list_font_size.clamp(10.0, 24.0);
    let list_font = app.list_font;
    let vp = app.viewports[pane_slot(pane)];
    let col_cfg = app.state.config.columns(pane);
    let ext_separate = crate::state::layout::ext_column_separate(&app.state, pane);
    let hit_name_only = app.state.config.hit_test_mode == HitTestMode::NameOnly;

    let (table_w, name_col_w) = crate::state::layout::list_table_width(&app.state, pane);

    // Sortable column header (GPUI uses ` ↑` / ` ↓`)
    let arrow = |field: SortField| -> &'static str {
        if state.sort_spec.field == field {
            if state.sort_spec.direction == SortDirection::Asc {
                " ↑"
            } else {
                " ↓"
            }
        } else {
            ""
        }
    };

    let name_hdr_color = if state.sort_spec.field == SortField::Name {
        pal.text_primary
    } else {
        pal.text_secondary
    };
    let mut header_row = row![button(
        text(format!(
            "{}{}",
            if is_drives {
                t(locale, TextKey::DrivesSection)
            } else {
                t(locale, TextKey::ColName)
            },
            arrow(SortField::Name)
        ))
        .size((list_fs - 1.5).max(10.0))
        .color(name_hdr_color)
        .wrapping(text::Wrapping::None)
    )
    .padding([2, 4])
    .width(Length::Fixed(name_col_w))
    .style(theme::gpui_ghost_button)
    .on_press(Message::Action(UiAction::SortBy {
        pane,
        field: SortField::Name,
    }))]
    .spacing(4)
    .padding([0, 6])
    .align_y(Alignment::Center);

    if is_drives {
        header_row = header_row
            .push(
                button(
                    text(format!(
                        "{}{}",
                        t(locale, TextKey::ColDriveType),
                        arrow(SortField::Type)
                    ))
                    .size(11),
                )
                .padding([2, 4])
                .width(110.0)
                .style(theme::menu_item_button)
                .on_press(Message::Action(UiAction::SortBy {
                    pane,
                    field: SortField::Type,
                })),
            )
            .push(
                button(
                    text(format!(
                        "{}{}",
                        t(locale, TextKey::ColDriveFree),
                        arrow(SortField::Size)
                    ))
                    .size(11),
                )
                .padding([2, 4])
                .width(96.0)
                .style(theme::menu_item_button)
                .on_press(Message::Action(UiAction::SortBy {
                    pane,
                    field: SortField::Size,
                })),
            )
            .push(
                container(
                    text(t(locale, TextKey::ColDriveTotal))
                        .size(11)
                        .color(pal.text_secondary),
                )
                .padding([2, 4])
                .width(96.0),
            );
    } else {
        for &col in &col_cfg.visible_columns {
            if col == ColumnKind::Extension && !ext_separate {
                continue;
            }
            let w = col_cfg.column_width(col);
            let field = col.sort_field();
            let is_sorted = state.sort_spec.field == field;
            let hdr_color = if is_sorted {
                pal.text_primary
            } else {
                pal.text_secondary
            };
            let is_right = col == ColumnKind::Size;
            let mut label = text(format!("{}{}", column_title(locale, col), arrow(field)))
                .size((list_fs - 1.5).max(10.0))
                .color(hdr_color)
                .wrapping(text::Wrapping::None);
            if is_right {
                label = label
                    .width(Length::Fill)
                    .align_x(iced::alignment::Horizontal::Right);
            }
            // The resize grip is a *nested* mouse area with a 1px vertical hairline
            // matching GPUI's `hdr-rsz` separator.
            let grip = mouse_area(
                container(container("").width(1).height(12).style(theme::hairline))
                    .width(Length::Fixed(COLUMN_GRIP_WIDTH))
                    .height(Length::Fixed(LIST_HEADER_HEIGHT - 8.0))
                    .align_x(Alignment::Center)
                    .align_y(Alignment::Center),
            )
            .interaction(iced::mouse::Interaction::ResizingHorizontally)
            .on_press(Message::Action(UiAction::GestureStartColumnResize {
                pane,
                col,
                origin_x: 0.0,
            }));
            let cell_row = if is_right {
                row![label, grip].spacing(2).align_y(Alignment::Center)
            } else {
                row![label, space::horizontal(), grip].align_y(Alignment::Center)
            };
            header_row = header_row.push(
                mouse_area(container(cell_row).padding([0, 4]).width(Length::Fixed(w))).on_press(
                    Message::Action(UiAction::GestureStartColumnDrag {
                        pane,
                        col,
                        origin_x: 0.0,
                    }),
                ),
            );
        }
    }

    let header = mouse_area(
        scrollable(
            container(header_row)
                .width(Length::Fixed(table_w))
                .style(move |th| theme::header_bar(th, pane_active)),
        )
        .id(header_scroll_id(pane))
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::hidden(),
        ))
        .width(Length::Fill)
        .height(Length::Fixed(LIST_HEADER_HEIGHT)),
    )
    .on_right_press(Message::Action(UiAction::OpenContextMenu {
        pane,
        kind: ContextMenuKind::ColumnHeader,
        position: Point2::new(260.0, 110.0),
    }));

    if let Some(err) = &state.last_error {
        return column![
            header,
            container(text(err.clone()).size(12).color(pal.danger)).padding(12),
        ]
        .width(Length::Fill)
        .height(Length::Fill)
        .into();
    }

    let hover_subfolder = match &app.state.gesture {
        GestureState::Dragging {
            hover:
                Some(DropTarget::Subfolder {
                    pane: hp,
                    target_dir,
                }),
            intent,
            ..
        } if *hp == pane => Some((
            target_dir.clone(),
            !matches!(intent, rc_core::DropIntent::Move(_)),
        )),
        _ => None,
    };

    let total = state.visible_len();
    let range = visible_range(total, row_h, vp.offset_y, vp.height);
    let top = range.start as f32 * row_h;
    let bottom = total.saturating_sub(range.end) as f32 * row_h;

    let rows = state
        .visible_entries()
        .enumerate()
        .skip(range.start)
        .take(range.len())
        .map(|(index, entry)| {
            let selected = state.selected_paths.contains(&entry.path);
            let is_cursor = index == state.cursor_index;
            let is_cut = app.state.cut_paths.contains(&entry.path);
            let kind = match (is_cursor, selected) {
                (true, true) => RowKind::CursorSelected,
                (true, false) => RowKind::Cursor,
                (false, true) => RowKind::Selected,
                (false, false) => RowKind::Normal,
            };
            let drop_mode = hover_subfolder
                .as_ref()
                .filter(|(dir, _)| dir == &entry.path)
                .map(|(_, is_copy)| *is_copy);

            let row_icon_sz = (list_fs + 2.0).min(row_h - 6.0).max(12.0);
            let is_active_sel = selected && pane_active;
            let icon_color = if is_active_sel {
                if is_drives || !entry.is_dir() {
                    pal.text_on_selected
                } else {
                    pal.folder_icon_on_selected
                }
            } else if is_drives {
                pal.accent
            } else if entry.is_dir() {
                pal.folder_icon
            } else {
                pal.file_icon
            };
            let icon_name = if is_drives {
                IconName::HardDrive
            } else {
                entry_icon_name(entry)
            };
            let icon_key =
                rc_platform::native_icon_cache_key(&entry.path, entry.is_dir(), &entry.extension);
            let icon_el: Element<'_, Message> = if app.state.config.use_native_icons && !is_drives {
                if let Some(handle) = app.icon_cache.get(&icon_key) {
                    image(handle.clone())
                        .width(row_icon_sz)
                        .height(row_icon_sz)
                        .into()
                } else {
                    svg_icon(icon_name, row_icon_sz, icon_color).into()
                }
            } else {
                svg_icon(icon_name, row_icon_sz, icon_color).into()
            };

            let display_name = if ext_separate && !entry.is_dir() && !entry.extension.is_empty() {
                &entry.stem
            } else {
                &entry.name
            };
            let name_color = if is_active_sel {
                pal.text_on_selected
            } else {
                pal.text_primary
            };
            let name_txt_el = {
                let mut el = text(display_name)
                    .size(list_fs)
                    .color(name_color)
                    .wrapping(text::Wrapping::None);
                if let Some(f) = list_font {
                    el = el.font(f);
                }
                el
            };
            let mut name_row = row![icon_el].spacing(6).align_y(Alignment::Center);
            if is_cut {
                name_row = name_row.push(svg_icon(IconName::Scissors, 12.0, pal.text_muted));
            }
            let name_el = name_row.push(name_txt_el);

            let mut row_cells = row![].spacing(4).align_y(Alignment::Center);
            if hit_name_only {
                let name_hit = mouse_area(name_el)
                    .on_press(Message::Action(UiAction::GesturePressRow {
                        pane,
                        index,
                        origin: Point2::new(0.0, 0.0),
                        button: rc_core::DragButton::Left,
                        modifiers: rc_core::DragModifiers {
                            shift: app.current_modifiers.shift(),
                            ctrl: app.current_modifiers.command(),
                        },
                    }))
                    .on_double_click(Message::Action(UiAction::RowDoubleClicked { pane, index }))
                    .on_right_press(Message::Action(UiAction::GesturePressRow {
                        pane,
                        index,
                        origin: Point2::new(0.0, 0.0),
                        button: rc_core::DragButton::Right,
                        modifiers: rc_core::DragModifiers {
                            shift: app.current_modifiers.shift(),
                            ctrl: app.current_modifiers.command(),
                        },
                    }));
                row_cells = row_cells.push(container(name_hit).width(Length::Fixed(name_col_w)));
            } else {
                row_cells = row_cells.push(container(name_el).width(Length::Fixed(name_col_w)));
            }

            if is_drives {
                let drive = app.state.drives.iter().find(|d| d.path == entry.path);
                let kind_str = drive
                    .map(|d| drive_kind_label(locale, d.kind))
                    .unwrap_or("");
                let free_str = drive
                    .and_then(|d| d.free_bytes)
                    .map(format_size)
                    .unwrap_or_else(|| "—".into());
                let total_str = drive
                    .and_then(|d| d.total_bytes)
                    .map(format_size)
                    .unwrap_or_else(|| "—".into());
                let drive_cell = |s: String, w: f32| {
                    let mut el = text(s).size((list_fs - 1.0).max(10.0)).width(w);
                    if let Some(f) = list_font {
                        el = el.font(f);
                    }
                    el
                };
                row_cells = row_cells
                    .push(drive_cell(kind_str.to_string(), 110.0))
                    .push(drive_cell(free_str, 96.0))
                    .push(drive_cell(total_str, 96.0));
            } else {
                for &col in &col_cfg.visible_columns {
                    if col == ColumnKind::Extension && !ext_separate {
                        continue;
                    }
                    let w = col_cfg.column_width(col);
                    let cell_txt = format_column_cell(
                        entry,
                        col,
                        state.folder_sizes.get(&entry.path).copied(),
                        locale,
                    );
                    let (fs, col_color, align_right) = match col {
                        ColumnKind::Size => (
                            (list_fs - 1.0).max(10.0),
                            if is_active_sel {
                                pal.text_on_selected_muted
                            } else {
                                pal.text_secondary
                            },
                            true,
                        ),
                        ColumnKind::Extension | ColumnKind::Type => (
                            (list_fs - 1.0).max(10.0),
                            if is_active_sel {
                                pal.text_on_selected_muted
                            } else {
                                pal.text_secondary
                            },
                            false,
                        ),
                        ColumnKind::Modified
                        | ColumnKind::Created
                        | ColumnKind::Accessed
                        | ColumnKind::Attributes
                        | ColumnKind::ParentPath => (
                            (list_fs - 1.5).max(10.0),
                            if is_active_sel {
                                pal.text_on_selected_muted
                            } else {
                                pal.text_muted
                            },
                            false,
                        ),
                    };
                    let mut el = text(cell_txt)
                        .size(fs)
                        .color(col_color)
                        .wrapping(text::Wrapping::None)
                        .width(Length::Fixed(w));
                    if align_right {
                        el = el.align_x(iced::alignment::Horizontal::Right);
                    }
                    if let Some(f) = list_font {
                        el = el.font(f);
                    }
                    row_cells = row_cells.push(el);
                }
            }

            let alt = index % 2 == 1;
            let row_inner = container(row_cells)
                .padding([0, 6])
                .height(row_h)
                .width(Length::Fixed(table_w))
                .align_y(Alignment::Center)
                .style(move |th| theme::row_ex(th, kind, pane_active, alt, is_cut, drop_mode));
            // 2.5px left accent stripe on unfocused-selection cursor row (GPUI parity).
            let row_box: Element<'_, Message> = if kind == RowKind::Cursor && pane_active {
                iced::widget::stack![
                    row_inner,
                    container(
                        container("")
                            .width(2.5)
                            .height(Length::Fixed((row_h - 4.0).max(8.0)))
                            .style(move |_| container::Style {
                                background: Some(iced::Background::Color(pal.accent)),
                                border: iced::Border {
                                    radius: 999.0.into(),
                                    ..iced::Border::default()
                                },
                                ..container::Style::default()
                            }),
                    )
                    .height(row_h)
                    .align_y(Alignment::Center),
                ]
                .into()
            } else {
                row_inner.into()
            };

            if hit_name_only {
                row_box
            } else {
                mouse_area(row_box)
                    .on_press(Message::Action(UiAction::GesturePressRow {
                        pane,
                        index,
                        origin: Point2::new(0.0, 0.0),
                        button: rc_core::DragButton::Left,
                        modifiers: rc_core::DragModifiers {
                            shift: app.current_modifiers.shift(),
                            ctrl: app.current_modifiers.command(),
                        },
                    }))
                    .on_double_click(Message::Action(UiAction::RowDoubleClicked { pane, index }))
                    .on_right_press(Message::Action(UiAction::GesturePressRow {
                        pane,
                        index,
                        origin: Point2::new(0.0, 0.0),
                        button: rc_core::DragButton::Right,
                        modifiers: rc_core::DragModifiers {
                            shift: app.current_modifiers.shift(),
                            ctrl: app.current_modifiers.command(),
                        },
                    }))
                    .into()
            }
        });

    let list_body = column![space().height(top)]
        .extend(rows)
        .push(space().height(bottom))
        .width(Length::Fixed(table_w));

    // `Direction::Both` keeps the vertical scrollbar pinned to the pane's right edge
    // (the old `Fixed(table_w)` scroller nested in an outer horizontal scroller put it
    // at the far end of the scrollable content, where it could never be reached).
    let scroller = scrollable(list_body)
        .id(scroll_id(pane))
        .direction(scrollable::Direction::Both {
            vertical: scrollable::Scrollbar::new().width(8).scroller_width(8),
            horizontal: scrollable::Scrollbar::new().width(8).scroller_width(8),
        })
        .height(Length::Fill)
        .width(Length::Fill)
        .on_scroll(move |viewport| {
            Message::View(ViewEvent::ListScrolled {
                pane,
                offset_x: viewport.absolute_offset().x,
                offset_y: viewport.absolute_offset().y,
                viewport_height: viewport.bounds().height,
            })
        });

    // Directory Opus behaviour: double-click on blank space goes to parent folder;
    // pressing and dragging on blank space starts marquee rubber-band selection.
    let blank_area = mouse_area(scroller)
        .on_press(Message::Action(UiAction::GesturePressBlank {
            pane,
            origin: Point2::new(0.0, 0.0),
            origin_content_y: 0.0,
            modifiers: rc_core::DragModifiers {
                shift: app.current_modifiers.shift(),
                ctrl: app.current_modifiers.command(),
            },
        }))
        .on_double_click(Message::Action(UiAction::GoUp(pane)))
        .on_right_press(Message::Action(UiAction::OpenContextMenu {
            pane,
            kind: ContextMenuKind::BlankArea,
            position: Point2::new(260.0, 220.0),
        }));

    let table = column![
        header,
        container(blank_area)
            .width(Length::Fill)
            .height(Length::Fill)
    ]
    .width(Length::Fill)
    .height(Length::Fill);

    table.into()
}

fn format_column_cell(
    entry: &FileEntry,
    col: ColumnKind,
    folder_size: Option<u64>,
    locale: Locale,
) -> String {
    match col {
        ColumnKind::Extension => {
            if entry.is_dir() {
                String::new()
            } else {
                entry.extension.clone()
            }
        }
        ColumnKind::Size => {
            if entry.is_dir() {
                folder_size
                    .map(format_size)
                    .unwrap_or_else(|| "<DIR>".to_string())
            } else {
                format_size(entry.size)
            }
        }
        ColumnKind::Modified => rc_platform::format_system_time_local(entry.modified),
        ColumnKind::Created => rc_platform::format_system_time_local(entry.created),
        ColumnKind::Accessed => rc_platform::format_system_time_local(entry.accessed),
        ColumnKind::Type => format_entry_type(entry, locale),
        ColumnKind::Attributes => format_entry_attributes(entry),
        ColumnKind::ParentPath => entry
            .path
            .parent()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default(),
    }
}

pub fn column_title(locale: Locale, col: ColumnKind) -> &'static str {
    match col {
        ColumnKind::Extension => t(locale, TextKey::ColExt),
        ColumnKind::Size => t(locale, TextKey::ColSize),
        ColumnKind::Modified => t(locale, TextKey::ColModified),
        ColumnKind::Created => t(locale, TextKey::ColCreated),
        ColumnKind::Accessed => t(locale, TextKey::ColAccessed),
        ColumnKind::Type => t(locale, TextKey::ColType),
        ColumnKind::Attributes => t(locale, TextKey::ColAttributes),
        ColumnKind::ParentPath => t(locale, TextKey::ColParentPath),
    }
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
