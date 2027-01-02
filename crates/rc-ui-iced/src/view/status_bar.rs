//! 1:1 GPUI replica status bar: `|`-separated stats (selected/total items, free/total space,
//! transient note) plus compact inline transfer/archive progress bars with accent/danger controls.

use iced::widget::{button, container, progress_bar, row, space, text};
use iced::{Alignment, Element, Length};
use rc_core::{t, TextKey, TransferStatus};

use crate::app::App;
use crate::message::Message;
use crate::state::layout::STATUS_BAR_HEIGHT;
use crate::state::UiAction;
use crate::theme::{self, Palette};

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let ui_fs = app.state.config.ui_font_size;
    let bar_fs = (ui_fs - 1.0).max(10.5);
    let pane = app.state.model.active_pane();
    let total_items = pane.visible_len();
    let (sel_count, sel_bytes) = pane.selected_stats();

    let mut parts = Vec::new();
    if pane.is_loading {
        parts.push(t(locale, TextKey::StatusLoading).to_string());
    } else if sel_count > 0 {
        parts.push(format!(
            "{} {sel_count} / {total_items} {} ({})",
            t(locale, TextKey::StatusSelected),
            t(locale, TextKey::StatusItems),
            super::file_list::format_size(sel_bytes)
        ));
    } else {
        parts.push(format!("{total_items} {}", t(locale, TextKey::StatusItems)));
    }

    if let Some(cur_local) = pane.current_path().as_local() {
        let matching_drive = app
            .state
            .drives
            .iter()
            .filter(|d| cur_local.starts_with(&d.path))
            .max_by_key(|d| d.path.as_os_str().len());
        if let Some(drv) = matching_drive {
            if let (Some(free), Some(total)) = (drv.free_bytes, drv.total_bytes) {
                parts.push(format!(
                    "{} {} / {}",
                    t(locale, TextKey::StatusFreeSpace),
                    super::file_list::format_size(free),
                    super::file_list::format_size(total)
                ));
            }
        }
    }

    if let Some(status) = &app.state.status {
        if !status.is_empty() {
            parts.push(status.clone());
        }
    }

    let mut content = row![text(parts.join("  |  "))
        .size(bar_fs)
        .color(pal.text_secondary)
        .wrapping(text::Wrapping::None)]
    .spacing(8)
    .align_y(Alignment::Center);

    if let Some(act) = &app.state.transfer.active {
        let p = &act.progress;
        let pct = if p.bytes_total > 0 {
            (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0) * 100.0
        } else if p.files_total > 0 {
            (p.files_done as f32 / p.files_total as f32).clamp(0.0, 1.0) * 100.0
        } else {
            0.0
        };
        let speed = super::file_list::format_size(p.bytes_per_sec);
        let q_len = app.state.transfer.queue.len();
        let pause_label = if p.status == TransferStatus::Paused {
            t(locale, TextKey::Resume)
        } else {
            t(locale, TextKey::Pause)
        };
        let status_txt = if q_len > 0 {
            format!(
                "({}/{}) {:.0}% ({speed}/s) (+{q_len} {})",
                p.files_done,
                p.files_total,
                pct,
                t(locale, TextKey::StatusQueuePending)
            )
        } else {
            format!(
                "({}/{}) {:.0}% ({speed}/s)",
                p.files_done, p.files_total, pct
            )
        };
        content = content
            .push(space::horizontal())
            .push(text(status_txt).size(bar_fs).color(pal.text_secondary))
            .push(progress_bar(0.0..=100.0, pct).girth(6).length(108))
            .push(
                button(text(pause_label).size(bar_fs).color(pal.accent))
                    .padding([0, 4])
                    .style(theme::gpui_ghost_button)
                    .on_press(Message::Action(UiAction::PauseOrResumeTransfer)),
            )
            .push(
                button(
                    text(t(locale, TextKey::Cancel))
                        .size(bar_fs)
                        .color(pal.danger),
                )
                .padding([0, 4])
                .style(theme::gpui_ghost_button)
                .on_press(Message::Action(UiAction::CancelTransfer)),
            );
    } else if let Some(arch) = &app.state.transfer.active_archive {
        let p = &arch.progress;
        let pct = if p.bytes_total > 0 {
            (p.bytes_done as f32 / p.bytes_total as f32).clamp(0.0, 1.0) * 100.0
        } else if p.files_total > 0 {
            (p.files_done as f32 / p.files_total as f32).clamp(0.0, 1.0) * 100.0
        } else {
            0.0
        };
        let verb = if p.is_compress {
            t(locale, TextKey::ArchiveLabelCompress)
        } else {
            t(locale, TextKey::ArchiveLabelExtract)
        };
        content = content
            .push(space::horizontal())
            .push(
                text(format!(
                    "{verb} {} ({}/{}): {:.0}%",
                    p.archive_name, p.files_done, p.files_total, pct
                ))
                .size(bar_fs)
                .color(pal.text_secondary),
            )
            .push(progress_bar(0.0..=100.0, pct).girth(6).length(108))
            .push(
                button(
                    text(t(locale, TextKey::Cancel))
                        .size(bar_fs)
                        .color(pal.danger),
                )
                .padding([0, 4])
                .style(theme::gpui_ghost_button)
                .on_press(Message::Action(UiAction::CancelArchive)),
            );
    }

    iced::widget::column![
        container("")
            .width(Length::Fill)
            .height(1)
            .style(theme::hairline),
        container(content)
            .padding([0, 10])
            .width(Length::Fill)
            .height(Length::Fixed(STATUS_BAR_HEIGHT - 1.0))
            .align_y(Alignment::Center)
            .style(theme::bar),
    ]
    .width(Length::Fill)
    .into()
}
