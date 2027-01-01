//! Modal overlay dispatcher — covers all 18 `ModalState` variants.
//!
//! Every modal layer uses `opaque(...)` + a capturing backdrop with left/right/middle
//! press handlers and `Interaction::Idle` so clicks, right-clicks, and hover never leak
//! through to the panes underneath (ARCHITECTURE.md §6.4).

pub mod confirm;
pub mod conflict;
pub mod context_menu;
pub mod forms;
pub mod info;
pub mod quick_jump;
pub mod search;
pub mod settings;

use iced::mouse::Interaction;
use iced::widget::{center, container, float, mouse_area, opaque, scrollable, Id};
use iced::{Element, Length, Vector};

use crate::app::App;
use crate::message::Message;
use crate::state::{ModalState, Point2, UiAction};
use crate::theme;

pub fn modal_text_input_id() -> Id {
    Id::new("rc-modal-text-input")
}

pub fn quick_jump_input_id() -> Id {
    Id::new("rc-quick-jump-input")
}

pub fn search_name_input_id() -> Id {
    Id::new("rc-search-name-input")
}

pub fn view(app: &App) -> Option<Element<'_, Message>> {
    let win_size = app.state.window_size;
    match &app.state.modal {
        ModalState::None => None,
        ModalState::ContextMenu {
            pane,
            kind,
            position,
        } => Some(wrap_menu(
            context_menu::context_menu(app, *pane, kind),
            *position,
            win_size,
        )),
        ModalState::RightDragMenu {
            sources,
            target_dir,
            position,
        } => Some(wrap_menu(
            context_menu::right_drag_menu(app, sources.len(), target_dir),
            *position,
            win_size,
        )),
        ModalState::TabDropMenu {
            source_pane,
            source_index,
            target_pane,
            target_index,
            position,
        } => Some(wrap_menu(
            context_menu::tab_drop_menu(
                app,
                *source_pane,
                *source_index,
                *target_pane,
                *target_index,
            ),
            *position,
            win_size,
        )),
        ModalState::SendToMenu {
            paths,
            targets,
            position,
            ..
        } => Some(wrap_menu(
            context_menu::sendto_menu(app, paths, targets),
            *position,
            win_size,
        )),
        other => {
            let (card, max_w, dismiss_on_backdrop) = match other {
                ModalState::Conflict {
                    info, apply_to_all, ..
                } => (conflict::view(app, info, *apply_to_all), 620.0, false),
                ModalState::Search { .. } => (search::view(app), 760.0, true),
                ModalState::QuickJump { .. } => (quick_jump::view(app), 680.0, true),
                ModalState::Settings(draft) => (settings::view(app, draft), 640.0, true),
                ModalState::Rename {
                    is_dir,
                    text,
                    stem_selected,
                    error,
                    ..
                } => (
                    forms::rename(app, *is_dir, text, *stem_selected, error.as_deref()),
                    480.0,
                    true,
                ),
                ModalState::NewItem {
                    is_dir,
                    text,
                    error,
                    ..
                } => (
                    forms::new_item(app, *is_dir, text, error.as_deref()),
                    460.0,
                    true,
                ),
                ModalState::AddressBar { text, error, .. } => {
                    (forms::address_bar(app, text, error.as_deref()), 560.0, true)
                }
                ModalState::TabAlias { text, color, .. } => {
                    (forms::tab_alias(app, text, *color), 440.0, true)
                }
                ModalState::Hotlist { new_label } => (forms::hotlist(app, new_label), 560.0, true),
                ModalState::ConfirmDelete {
                    paths, permanent, ..
                } => (confirm::delete(app, paths, *permanent), 460.0, true),
                ModalState::ConfirmCloseLockedTab {
                    pane,
                    tab_id,
                    title,
                } => (
                    confirm::close_locked_tab(app, *pane, *tab_id, title),
                    440.0,
                    true,
                ),
                ModalState::About { active_tab } => (info::about(app, *active_tab), 580.0, true),
                ModalState::Properties {
                    path,
                    entry,
                    folder_size,
                    measuring,
                } => (
                    info::properties(app, path, entry, *folder_size, *measuring),
                    520.0,
                    true,
                ),
                ModalState::FolderSize {
                    display_label,
                    stats,
                    calculating,
                    cancelled,
                    ..
                } => (
                    info::folder_size(app, display_label, stats, *calculating, *cancelled),
                    480.0,
                    true,
                ),
                _ => unreachable!(),
            };
            Some(wrap_dialog(card, max_w, win_size, dismiss_on_backdrop))
        }
    }
}

fn wrap_dialog(
    inner: Element<'_, Message>,
    max_w: f32,
    win_size: (f32, f32),
    dismiss_on_backdrop: bool,
) -> Element<'_, Message> {
    let max_h = (win_size.1 - 48.0).max(160.0);
    let card = container(scrollable(inner).width(Length::Fill))
        .padding(18)
        .max_width(max_w)
        .max_height(max_h)
        .width(Length::Fill)
        .style(theme::modal_card);

    // Swallow left/right/middle presses on the card itself so they never hit the backdrop.
    let card = mouse_area(card)
        .interaction(Interaction::Idle)
        .on_press(Message::Action(UiAction::Noop))
        .on_right_press(Message::Action(UiAction::Noop))
        .on_middle_press(Message::Action(UiAction::Noop));

    let backdrop_action = if dismiss_on_backdrop {
        UiAction::CloseModal
    } else {
        UiAction::Noop
    };

    opaque(
        mouse_area(
            center(card)
                .padding(24)
                .width(Length::Fill)
                .height(Length::Fill)
                .style(theme::modal_backdrop),
        )
        .interaction(Interaction::Idle)
        .on_press(Message::Action(backdrop_action.clone()))
        .on_right_press(Message::Action(backdrop_action.clone()))
        .on_middle_press(Message::Action(backdrop_action)),
    )
}

fn wrap_menu<'a>(
    inner: Element<'a, Message>,
    pos: Point2,
    win_size: (f32, f32),
) -> Element<'a, Message> {
    let menu_w = 248.0;
    let max_menu_h = (win_size.1 - 16.0).max(120.0);
    // Conservative estimate so tall item context menus open upward near the bottom edge.
    let menu_h_est = 440.0f32.min(max_menu_h);
    let x = pos.x.clamp(8.0, (win_size.0 - menu_w - 8.0).max(8.0));
    let y = pos.y.clamp(8.0, (win_size.1 - menu_h_est - 8.0).max(8.0));

    let card = container(scrollable(inner).width(Length::Fill))
        .padding(6)
        .width(menu_w)
        .max_height(max_menu_h)
        .style(theme::menu_card);

    let card = mouse_area(card)
        .interaction(Interaction::Idle)
        .on_press(Message::Action(UiAction::Noop))
        .on_right_press(Message::Action(UiAction::Noop))
        .on_middle_press(Message::Action(UiAction::Noop));

    let positioned = float(card).translate(move |_b, _v| Vector::new(x, y));

    opaque(
        mouse_area(
            container(positioned)
                .width(Length::Fill)
                .height(Length::Fill),
        )
        .interaction(Interaction::Idle)
        .on_press(Message::Action(UiAction::CloseModal))
        .on_right_press(Message::Action(UiAction::CloseModal))
        .on_middle_press(Message::Action(UiAction::CloseModal)),
    )
}
