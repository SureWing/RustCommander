use iced::widget::{container, row, space, text};
use iced::{Element, Length};

use crate::app::App;
use crate::message::Message;
use crate::theme;

/// Bottom status line: selection stats + transient status/errors.
/// TODO(M3): transfer progress bar + cancel, toasts.
pub fn view(app: &App) -> Element<'_, Message> {
    let pane = app.state.model.active_pane();
    let (sel_count, sel_bytes) = pane.selected_stats();
    let summary = if pane.is_loading {
        "加载中…".to_string()
    } else {
        format!(
            "{} 项 · 已选 {} 项 ({})",
            pane.visible_len(),
            sel_count,
            super::file_list::format_size(sel_bytes)
        )
    };
    let status = app.state.status.clone().unwrap_or_default();

    container(row![
        text(summary).size(12),
        space::horizontal(),
        text(status).size(12)
    ])
    .padding([2, 8])
    .width(Length::Fill)
    .style(theme::bar)
    .into()
}
