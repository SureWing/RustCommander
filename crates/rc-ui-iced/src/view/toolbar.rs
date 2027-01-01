//! Top toolbar with core navigation, file operation, and tool triggers.

use iced::widget::{button, container, row, rule, scrollable, text};
use iced::{Alignment, Element, Length};
use rc_core::{t, TextKey};

use crate::app::App;
use crate::message::Message;
use crate::state::layout::TOOLBAR_HEIGHT;
use crate::state::UiAction;
use crate::theme;

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let active = app.state.model.active;
    let pane_state = app.state.pane(active);
    let can_back = pane_state.tabs.can_go_back();
    let can_fwd = pane_state.tabs.can_go_forward();

    let btn = |label: String, action: UiAction, enabled: bool| {
        let mut b = button(text(label).size(12))
            .padding([3, 7])
            .style(theme::flat_button);
        if enabled {
            b = b.on_press(Message::Action(action));
        }
        b
    };

    let nav_group = row![
        btn("←".into(), UiAction::GoBack(active), can_back),
        btn("→".into(), UiAction::GoForward(active), can_fwd),
        btn("↑".into(), UiAction::GoUp(active), true),
        btn("⟳".into(), UiAction::Refresh(active), true),
        btn("⇄".into(), UiAction::SwapPanes, true),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    let file_group = row![
        btn(
            format!("F5 {}", t(locale, TextKey::BtnCopy)),
            UiAction::CopyToOpposite,
            true
        ),
        btn(
            format!("F6 {}", t(locale, TextKey::BtnMove)),
            UiAction::MoveToOpposite,
            true
        ),
        btn(
            format!("F7 {}", t(locale, TextKey::BtnNewFolder)),
            UiAction::OpenNewItemModal {
                pane: active,
                is_dir: true,
            },
            true,
        ),
        btn(
            format!("F2 {}", t(locale, TextKey::BtnRename)),
            UiAction::OpenRenameModal(active),
            true,
        ),
        btn(
            format!("Del {}", t(locale, TextKey::BtnDelete)),
            UiAction::RequestDelete { permanent: false },
            true,
        ),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    let hidden_label = if app.state.config.show_hidden {
        format!("👁 {}", t(locale, TextKey::BtnToggleHidden))
    } else {
        t(locale, TextKey::BtnToggleHidden).to_string()
    };

    let tools_group = row![
        btn(
            format!("⚡ {}", t(locale, TextKey::BtnQuickJump)),
            UiAction::OpenQuickJump,
            true,
        ),
        btn(
            format!("🔍 {}", t(locale, TextKey::BtnSearch)),
            UiAction::OpenSearch,
            true,
        ),
        btn(
            format!("★ {}", t(locale, TextKey::BtnHotlist)),
            UiAction::OpenHotlist,
            true,
        ),
        btn(
            format!("📊 {}", t(locale, TextKey::BtnFolderSize)),
            UiAction::OpenFolderSize {
                pane: active,
                targets: None,
            },
            true,
        ),
        btn(
            t(locale, TextKey::BtnCopyPathSmart).to_string(),
            UiAction::CopySmartPath,
            true,
        ),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    let right_group = row![
        btn(hidden_label, UiAction::ToggleHidden, true),
        btn(
            t(locale, TextKey::BtnSplitLayout).to_string(),
            UiAction::CycleSplitLayout,
            true,
        ),
        btn(
            t(locale, TextKey::BtnSidebar).to_string(),
            UiAction::ToggleSidebar,
            true,
        ),
        btn(
            format!("⚙ {}", t(locale, TextKey::BtnSettings)),
            UiAction::OpenSettings,
            true,
        ),
        btn("?".into(), UiAction::OpenAbout { tab: 0 }, true),
    ]
    .spacing(3)
    .align_y(Alignment::Center);

    // A vertical rule has `Length::Fill` height; inside the toolbar row that would
    // stretch the whole bar (and, through the horizontal scrollable, half the window).
    // Wrap it in a fixed-height box so the separator stays a short hairline.
    let divider = || container(rule::vertical(1)).width(1).height(16);

    let bar_content = row![
        nav_group,
        divider(),
        file_group,
        divider(),
        tools_group,
    ]
    .spacing(6)
    .align_y(Alignment::Center);

    // Only the left group scrolls; `right_group` stays pinned to the right edge.
    let scroller = scrollable(bar_content)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::new().width(2).scroller_width(2),
        ))
        .width(Length::Fill)
        .height(Length::Fill);

    container(
        row![scroller, right_group]
            .spacing(6)
            .align_y(Alignment::Center),
    )
    .padding([4, 6])
    .width(Length::Fill)
    .height(Length::Fixed(TOOLBAR_HEIGHT))
    .style(theme::bar)
    .into()
}
