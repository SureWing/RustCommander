use iced::widget::{container, row, text};
use iced::{Element, Length};
use rc_core::{PaneId, TabLockMode};

use crate::app::App;
use crate::message::Message;
use crate::theme;

/// Tab strip. Display-only in the skeleton.
/// TODO(M2): select / close / middle-click close / lock toggle / alias / color /
///           drag-reorder & cross-pane move / multi-row & fixed-width modes.
pub fn view(app: &App, pane: PaneId) -> Element<'_, Message> {
    let tabs = app.state.pane(pane).tabs.tabs();
    let active_idx = app.state.pane(pane).tabs.active_index();

    let items = tabs.iter().enumerate().map(|(i, tab)| {
        let lock = match tab.lock_mode {
            TabLockMode::Unlocked => "",
            _ => "🔒 ",
        };
        let title = tab
            .alias
            .clone()
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| tab.current_path.display_name());
        let is_active = i == active_idx;
        container(text(format!("{lock}{title}")).size(12))
            .padding([2, 8])
            .style(move |t| theme::tab(t, is_active))
            .into()
    });

    container(row(items).spacing(2))
        .padding([2, 4])
        .width(Length::Fill)
        .style(theme::bar)
        .into()
}
