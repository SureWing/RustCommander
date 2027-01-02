//! 1:1 GPUI replica top chrome:
//! - Row 1 (`menu_bar`): Lucide SVG action buttons matching `rc-ui` order & spacing
//! - Row 2 (`drive_bar`): `This PC` + drive pills on the left, smart filter input on the right.

use iced::widget::{button, column, container, row, scrollable, text, text_input};
use iced::{Alignment, Element, Length};
use rc_core::{t, ColumnKind, HitTestMode, TextKey};
use rc_vfs::VfsPath;

use crate::app::App;
use crate::message::Message;
use crate::state::layout::{DRIVE_BAR_HEIGHT, MENU_BAR_HEIGHT};
use crate::state::{ModalState, UiAction};
use crate::theme::{self, Palette};
use crate::widgets::icon::{svg_icon, IconName};

pub fn view(app: &App) -> Element<'_, Message> {
    let locale = app.state.locale();
    let pal = Palette::for_mode(app.state.config.theme);
    let active = app.state.model.active;
    let ui_fs = app.state.config.ui_font_size;
    let btn_fs = (ui_fs - 0.5).max(10.5);
    let icon_sz = (ui_fs + 1.0).max(12.0);

    let tb_btn = |label: &'static str,
                  icon: Option<IconName>,
                  is_active: bool,
                  action: UiAction|
     -> Element<'_, Message> {
        let mut inner = row![].spacing(4).align_y(Alignment::Center);
        if let Some(ic) = icon {
            inner = inner.push(svg_icon(ic, icon_sz, pal.text_secondary));
        }
        inner = inner.push(
            text(label)
                .size(btn_fs)
                .color(pal.text_primary)
                .wrapping(text::Wrapping::None),
        );
        button(inner)
            .padding([3, 8])
            .style(move |th, st| theme::gpui_toolbar_button(th, st, is_active))
            .on_press(Message::Action(action))
            .into()
    };

    let show_sidebar = app.state.config.show_sidebar;
    let show_hidden = app.state.config.show_hidden;
    let ext_separate = app
        .state
        .config
        .columns(active)
        .is_column_visible(ColumnKind::Extension);
    let name_only = app.state.config.hit_test_mode == HitTestMode::NameOnly;

    let menu_items = row![
        tb_btn(
            t(locale, TextKey::BtnSidebar),
            Some(IconName::PanelLeft),
            show_sidebar,
            UiAction::ToggleSidebar,
        ),
        tb_btn(
            t(locale, TextKey::BtnHotlist),
            Some(IconName::Star),
            false,
            UiAction::OpenHotlist,
        ),
        tb_btn(
            t(locale, TextKey::BtnQuickJump),
            Some(IconName::Zap),
            matches!(app.state.modal, ModalState::QuickJump { .. }),
            UiAction::OpenQuickJump,
        ),
        tb_btn(
            t(locale, TextKey::BtnSearch),
            Some(IconName::Search),
            matches!(app.state.modal, ModalState::Search { .. }),
            UiAction::OpenSearch,
        ),
        tb_btn(
            t(locale, TextKey::BtnFolderSize),
            Some(IconName::ChartPie),
            false,
            UiAction::OpenFolderSize {
                pane: active,
                targets: None,
            },
        ),
        tb_btn(
            t(locale, TextKey::BtnCopyPathSmart),
            Some(IconName::ClipboardCopy),
            false,
            UiAction::CopySmartPath,
        ),
        tb_btn(
            t(locale, TextKey::BtnToggleHidden),
            None,
            show_hidden,
            UiAction::ToggleHidden,
        ),
        tb_btn(
            t(locale, TextKey::BtnExtMode),
            None,
            ext_separate,
            UiAction::ToggleExtensionMode,
        ),
        tb_btn(
            t(locale, TextKey::BtnHitMode),
            None,
            name_only,
            UiAction::ToggleHitTestMode,
        ),
        tb_btn(
            t(locale, TextKey::BtnSplitLayout),
            Some(IconName::Columns2),
            false,
            UiAction::CycleSplitLayout,
        ),
        tb_btn(
            t(locale, TextKey::BtnTheme),
            None,
            false,
            UiAction::ToggleTheme,
        ),
        tb_btn(
            t(locale, TextKey::BtnLang),
            None,
            false,
            UiAction::ToggleLocale,
        ),
        tb_btn(
            t(locale, TextKey::BtnSettings),
            Some(IconName::Settings),
            matches!(app.state.modal, ModalState::Settings(_)),
            UiAction::OpenSettings,
        ),
        tb_btn(
            t(locale, TextKey::BtnAbout),
            Some(IconName::Info),
            matches!(app.state.modal, ModalState::About { .. }),
            UiAction::OpenAbout { tab: 0 },
        ),
    ]
    .spacing(4)
    .align_y(Alignment::Center);

    let menu_bar = container(
        scrollable(menu_items)
            .direction(scrollable::Direction::Horizontal(
                scrollable::Scrollbar::hidden(),
            ))
            .width(Length::Fill),
    )
    .padding([3, 8])
    .width(Length::Fill)
    .height(Length::Fixed(MENU_BAR_HEIGHT))
    .align_y(Alignment::Center)
    .style(theme::toolbar_row);

    // Row 2: drive pills (left) + smart quick filter box (right)
    let is_drives = matches!(app.state.pane(active).current_path(), VfsPath::Drives);
    let drv_icon_sz = ui_fs.max(11.0);
    let mut drives_row = row![button(
        row![
            svg_icon(IconName::HardDrive, drv_icon_sz, pal.accent),
            text(t(locale, TextKey::ThisPc))
                .size(btn_fs)
                .color(pal.text_primary)
                .wrapping(text::Wrapping::None),
        ]
        .spacing(4)
        .align_y(Alignment::Center),
    )
    .padding([2, 7])
    .style(move |th, st| theme::gpui_toolbar_button(th, st, is_drives))
    .on_press(Message::Action(UiAction::NavigatePane {
        pane: active,
        path: VfsPath::Drives,
    }))]
    .spacing(4)
    .align_y(Alignment::Center);

    for d in &app.state.drives {
        let p = d.path.clone();
        drives_row = drives_row.push(
            button(
                row![
                    svg_icon(IconName::HardDrive, drv_icon_sz, pal.text_secondary),
                    text(d.label.clone())
                        .size(btn_fs)
                        .color(pal.text_primary)
                        .wrapping(text::Wrapping::None),
                ]
                .spacing(4)
                .align_y(Alignment::Center),
            )
            .padding([2, 7])
            .style(move |th, st| theme::gpui_toolbar_button(th, st, false))
            .on_press(Message::Action(UiAction::NavigatePane {
                pane: active,
                path: VfsPath::Local(p.clone()),
            })),
        );
    }

    let drives_scroll = scrollable(drives_row)
        .direction(scrollable::Direction::Horizontal(
            scrollable::Scrollbar::hidden(),
        ))
        .width(Length::Fill);

    let active_pane = app.state.pane(active);
    let filter_text = active_pane.quick_filter().to_string();
    let has_filter = !filter_text.trim().is_empty();
    let shown = active_pane.visible_len();
    let total = active_pane
        .entries
        .iter()
        .filter(|e| active_pane.show_hidden || !e.is_hidden())
        .count();

    let mut filter_box = row![
        svg_icon(
            IconName::ListFilter,
            14.0,
            if has_filter {
                pal.accent
            } else {
                pal.text_muted
            },
        ),
        text_input(t(locale, TextKey::SmartFilterPlaceholder), &filter_text)
            .id(super::file_list::quick_filter_id(active))
            .size(btn_fs)
            .padding([2, 6])
            .width(Length::Fill)
            .on_input(move |s| Message::Action(UiAction::SetQuickFilter {
                pane: active,
                query: s,
            })),
    ]
    .spacing(5)
    .width(Length::Fixed(270.0))
    .align_y(Alignment::Center);

    if has_filter {
        filter_box = filter_box
            .push(
                container(
                    text(format!("{shown}/{total}"))
                        .size((ui_fs - 2.0).max(9.5))
                        .color(pal.accent)
                        .wrapping(text::Wrapping::None),
                )
                .padding([1, 5])
                .style(theme::pill_badge),
            )
            .push(
                button(svg_icon(IconName::X, 11.0, pal.text_muted))
                    .padding([2, 3])
                    .style(theme::gpui_ghost_button)
                    .on_press(Message::Action(UiAction::ClearQuickFilter(active))),
            );
    }

    let drive_bar = container(
        row![drives_scroll, filter_box]
            .spacing(8)
            .align_y(Alignment::Center),
    )
    .padding([3, 8])
    .width(Length::Fill)
    .height(Length::Fixed(DRIVE_BAR_HEIGHT))
    .align_y(Alignment::Center)
    .style(theme::drive_row);

    column![
        menu_bar,
        container("")
            .width(Length::Fill)
            .height(1)
            .style(theme::hairline),
        drive_bar,
        container("")
            .width(Length::Fill)
            .height(1)
            .style(theme::hairline),
    ]
    .width(Length::Fill)
    .into()
}
