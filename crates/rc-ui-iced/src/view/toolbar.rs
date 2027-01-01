use iced::widget::{button, container, row, text};
use iced::{Element, Length};

use crate::app::App;
use crate::message::Message;
use crate::state::UiAction;
use crate::theme;

/// Top toolbar. TODO(M4): full TC/DOpus toolbar, hotlist, drive buttons, settings.
pub fn view(app: &App) -> Element<'_, Message> {
    let active = app.state.model.active;
    let hidden_label = if app.state.config.show_hidden {
        "隐藏文件: 显示"
    } else {
        "隐藏文件: 隐藏"
    };
    let btn = |label: &'static str, action: UiAction| {
        button(text(label).size(12))
            .padding([2, 8])
            .on_press(Message::Action(action))
    };

    container(
        row![
            btn("↑ 上级", UiAction::GoUp(active)),
            btn("⟳ 刷新", UiAction::Refresh(active)),
            btn("⇄ 切换面板", UiAction::SwitchActivePane),
            btn(hidden_label, UiAction::ToggleHidden),
        ]
        .spacing(4),
    )
    .padding(4)
    .width(Length::Fill)
    .style(theme::bar)
    .into()
}
