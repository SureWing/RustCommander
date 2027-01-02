//! Bottom status line: selection stats, active transfer/archive progress bars with
//! pause/cancel buttons, free space, and transient status notes.

use iced::widget::{button, container, progress_bar, row, space, text};
use iced::{Alignment, Element, Length};
use rc_core::{t, TextKey, TransferStatus};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme::{self, Palette};

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let pane = app.state.model.active_pane();
    let (sel_count, sel_bytes) = pane.selected_stats();

    let summary = if pane.is_loading {
        t(locale, TextKey::StatusLoading).to_string()
    } else if sel_count > 0 {
        format!(
            "{} {} · {} {} ({})",
            pane.visible_len(),
            t(locale, TextKey::StatusItems),
            t(locale, TextKey::StatusSelected),
            sel_count,
            super::file_list::format_size(sel_bytes)
        )
    } else {
        format!("{} {}", pane.visible_len(), t(locale, TextKey::StatusItems))
    };

    let mut content = row![text(summary)
        .size(12)
        .color(pal.text_secondary)
        .wrapping(text::Wrapping::None)]
    .spacing(10)
    .align_y(Alignment::Center);

    if !pane.quick_filter().is_empty() {
        content = content.push(
            text(format!(
                "{}: {}",
                t(locale, TextKey::StatusFilterPrefix),
                pane.quick_filter()
            ))
            .size(12)
            .color(pal.accent),
        );
    }

    // Active transfer progress bar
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
            format!("{}/{} · {speed}/s · +{q_len}", p.files_done, p.files_total)
        } else {
            format!("{}/{} · {speed}/s", p.files_done, p.files_total)
        };
        content = content
            .push(space::horizontal())
            .push(text(status_txt).size(11).color(pal.text_primary))
            .push(progress_bar(0.0..=100.0, pct).girth(8).length(140))
            .push(
                button(text(pause_label).size(11))
                    .padding([1, 6])
                    .style(theme::flat_button)
                    .on_press(Message::Action(UiAction::PauseOrResumeTransfer)),
            )
            .push(
                button(text(t(locale, TextKey::Cancel)).size(11))
                    .padding([1, 6])
                    .style(theme::danger_button)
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
                    "{verb}: {} ({}/{})",
                    p.archive_name, p.files_done, p.files_total
                ))
                .size(11)
                .color(pal.text_primary),
            )
            .push(progress_bar(0.0..=100.0, pct).girth(8).length(120))
            .push(
                button(text(t(locale, TextKey::Cancel)).size(11))
                    .padding([1, 6])
                    .style(theme::danger_button)
                    .on_press(Message::Action(UiAction::CancelArchive)),
            );
    } else {
        let status = app.state.status.clone().unwrap_or_default();
        content = content.push(space::horizontal()).push(
            text(status)
                .size(11)
                .color(pal.text_muted)
                .wrapping(text::Wrapping::None),
        );
    }

    container(content)
        .padding([3, 8])
        .width(Length::Fill)
        .style(theme::bar)
        .into()
}
