//! Virtualized file list with configurable columns, sort headers, native icons,
//! quick filter bar, cut dimming, hit-test modes, and context menus.

use iced::widget::{
    button, column, container, image, mouse_area, row, scrollable, space, text, text_input, Id,
};
use iced::{Alignment, Element, Length};
use rc_core::{
    format_entry_attributes, format_entry_type, t, ColumnKind, ExtensionColumnMode, HitTestMode,
    Locale, PaneId, SortDirection, SortField, TextKey,
};
use rc_vfs::{FileEntry, VfsPath};

use crate::app::{pane_slot, App};
use crate::message::{Message, ViewEvent};
use crate::state::{drive_kind_label, ContextMenuKind, DropTarget, GestureState, Point2, UiAction};
use crate::theme::{self, Palette, RowKind};
use crate::widgets::icon::fallback_glyph;
use crate::widgets::virtual_list::visible_range;

pub fn scroll_id(pane: PaneId) -> Id {
    match pane {
        PaneId::Left => Id::new("rc-file-list-left"),
        PaneId::Right => Id::new("rc-file-list-right"),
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
    let list_fs = app.state.config.list_font_size.clamp(10.0, 22.0);
    let vp = app.viewports[pane_slot(pane)];
    let col_cfg = app.state.config.columns(pane);
    let ext_separate = app.state.config.ext_column_mode == ExtensionColumnMode::Separate;
    let hit_name_only = app.state.config.hit_test_mode == HitTestMode::NameOnly;

    // Sortable column header
    let arrow = |field: SortField| -> &'static str {
        if state.sort_spec.field == field {
            if state.sort_spec.direction == SortDirection::Asc {
                " ▲"
            } else {
                " ▼"
            }
        } else {
            ""
        }
    };

    let mut header_row = row![button(
        text(format!(
            "{}{}",
            t(locale, TextKey::ColName),
            arrow(SortField::Name)
        ))
        .size(11)
        .wrapping(text::Wrapping::None)
    )
    .padding([2, 4])
    .width(Length::Fill)
    .style(theme::menu_item_button)
    .on_press(Message::Action(UiAction::SortBy {
        pane,
        field: SortField::Name,
    }))]
    .spacing(4)
    .padding([2, 4])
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
                text(t(locale, TextKey::ColDriveTotal))
                    .size(11)
                    .color(pal.text_secondary)
                    .width(96.0),
            );
    } else {
        for &col in &col_cfg.visible_columns {
            if col == ColumnKind::Extension && !ext_separate {
                continue;
            }
            let w = col_cfg.column_width(col);
            let field = col.sort_field();
            header_row = header_row.push(
                button(
                    text(format!("{}{}", column_title(locale, col), arrow(field)))
                        .size(11)
                        .wrapping(text::Wrapping::None),
                )
                .padding([2, 4])
                .width(w)
                .style(theme::menu_item_button)
                .on_press(Message::Action(UiAction::SortBy { pane, field })),
            );
        }
    }

    let header = mouse_area(
        container(header_row)
            .width(Length::Fill)
            .style(move |th| theme::header_bar(th, pane_active)),
    )
    .on_right_press(Message::Action(UiAction::OpenContextMenu {
        pane,
        kind: ContextMenuKind::ColumnHeader,
        position: Point2::new(260.0, 110.0),
    }));

    // Quick filter bar (shown when non-empty or opened via `/`)
    let q_val = state.quick_filter();
    let filter_bar: Option<Element<'_, Message>> = if app.state.is_quick_filter_visible(pane) {
        Some(
            container(
                row![
                    text(t(locale, TextKey::StatusFilterPrefix))
                        .size(11)
                        .color(pal.accent),
                    text_input(t(locale, TextKey::SmartFilterPlaceholder), q_val)
                        .id(quick_filter_id(pane))
                        .size(12)
                        .padding([2, 6])
                        .on_input(move |s| {
                            Message::Action(UiAction::SetQuickFilter { pane, query: s })
                        }),
                    button(text("×").size(12))
                        .padding([1, 6])
                        .style(theme::flat_button)
                        .on_press(Message::Action(UiAction::ClearQuickFilter(pane))),
                ]
                .spacing(6)
                .align_y(Alignment::Center),
            )
            .padding([3, 6])
            .width(Length::Fill)
            .style(theme::bar)
            .into(),
        )
    } else {
        None
    };

    if let Some(err) = &state.last_error {
        let mut col_el = column![header];
        if let Some(fb) = filter_bar {
            col_el = col_el.push(fb);
        }
        return col_el
            .push(container(text(err.clone()).size(12).color(pal.danger)).padding(12))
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
    let bottom = (total - range.end) as f32 * row_h;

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

            let icon_key =
                rc_platform::native_icon_cache_key(&entry.path, entry.is_dir(), &entry.extension);
            let icon_el: Element<'_, Message> = if app.state.config.use_native_icons {
                if let Some(handle) = app.icon_cache.get(&icon_key) {
                    image(handle.clone()).width(16).height(16).into()
                } else {
                    text(fallback_glyph(entry.is_dir(), &entry.extension))
                        .size(13)
                        .width(18)
                        .into()
                }
            } else {
                text(fallback_glyph(entry.is_dir(), &entry.extension))
                    .size(13)
                    .width(18)
                    .into()
            };

            let display_name = if ext_separate && !entry.is_dir() && !entry.extension.is_empty() {
                &entry.stem
            } else {
                &entry.name
            };
            let prefix = if is_cut { "✂ " } else { "" };
            let name_txt = format!("{prefix}{display_name}");
            let name_el = row![
                icon_el,
                text(name_txt).size(list_fs).wrapping(text::Wrapping::None),
            ]
            .spacing(5)
            .align_y(Alignment::Center);

            let target_path = entry.path.clone();
            let is_dir = entry.is_dir();
            let menu_pos = Point2::new(
                240.0,
                110.0 + ((index as f32 * row_h) - vp.offset_y).clamp(0.0, 500.0),
            );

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
                    .on_right_press(Message::Action(UiAction::OpenContextMenu {
                        pane,
                        kind: ContextMenuKind::Item {
                            target: target_path.clone(),
                            is_dir,
                        },
                        position: menu_pos,
                    }));
                row_cells = row_cells.push(container(name_hit).width(Length::Fill));
            } else {
                row_cells = row_cells.push(container(name_el).width(Length::Fill));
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
                row_cells = row_cells
                    .push(text(kind_str).size(list_fs - 1.0).width(110.0))
                    .push(text(free_str).size(list_fs - 1.0).width(96.0))
                    .push(text(total_str).size(list_fs - 1.0).width(96.0));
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
                    row_cells = row_cells.push(
                        text(cell_txt)
                            .size((list_fs - 1.0).max(10.0))
                            .wrapping(text::Wrapping::None)
                            .width(w),
                    );
                }
            }

            let alt = index % 2 == 1;
            let row_box = container(row_cells)
                .padding([0, 6])
                .height(row_h)
                .width(Length::Fill)
                .align_y(Alignment::Center)
                .style(move |th| theme::row(th, kind, pane_active, alt, drop_mode));

            if hit_name_only {
                row_box.into()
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
                    .on_right_press(Message::Action(UiAction::OpenContextMenu {
                        pane,
                        kind: ContextMenuKind::Item {
                            target: target_path,
                            is_dir,
                        },
                        position: menu_pos,
                    }))
                    .into()
            }
        });

    let list_body = column![space().height(top)]
        .extend(rows)
        .push(space().height(bottom))
        .width(Length::Fill);

    let scroller = scrollable(list_body)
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

    let mut out = column![header];
    if let Some(fb) = filter_bar {
        out = out.push(fb);
    }
    out.push(blank_area)
        .width(Length::Fill)
        .height(Length::Fill)
        .into()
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
