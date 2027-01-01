//! iced application glue: boot / update / view / subscription / theme.

use iced::widget::operation;
use iced::{window, Size, Task, Theme};
use rc_core::{PaneId, ThemeMode};

use crate::message::{Message, ViewEvent};
use crate::state::{reducer, AppState, Effect, StateInit, UiEffect};
use crate::{keymap, services, subscriptions, theme, view};

pub use crate::state::StateInit as BootConfig;

/// Process-level launch knobs decided by `rc-app-iced` before the event loop starts.
#[derive(Debug, Clone)]
pub struct LaunchOptions {
    pub maximized: bool,
    pub size: Size,
    /// Leaked `'static` font family name (iced fonts need `&'static str`).
    pub ui_font: Option<&'static str>,
}

/// Per-pane scroll bookkeeping needed for list virtualization. View-only, so it is kept
/// outside `AppState` on purpose.
#[derive(Debug, Default, Clone, Copy)]
pub struct ListViewport {
    pub offset_y: f32,
    pub height: f32,
}

pub struct App {
    pub state: AppState,
    pub viewports: [ListViewport; 2],
}

impl App {
    fn boot(init: StateInit) -> (Self, Task<Message>) {
        let mut app = Self {
            state: AppState::new(init),
            viewports: [ListViewport::default(); 2],
        };
        let effects = reducer::boot(&mut app.state);
        let task = app.run_effects(effects);
        let sysinfo_task = iced::system::information()
            .map(|info| Message::View(ViewEvent::SystemInfo(Box::new(info))));
        (app, Task::batch([task, sysinfo_task]))
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Action(action) => {
                let effects = reducer::reduce(&mut self.state, action);
                self.run_effects(effects)
            }
            Message::Backend(event) => {
                let effects = reducer::apply(&mut self.state, event);
                self.run_effects(effects)
            }
            Message::View(ViewEvent::ListScrolled {
                pane,
                offset_y,
                viewport_height,
            }) => {
                let vp = &mut self.viewports[pane_slot(pane)];
                vp.offset_y = offset_y;
                vp.height = viewport_height;
                Task::none()
            }
            Message::View(ViewEvent::Keyboard(event)) => {
                match keymap::map_key(&event, self.state.modal.is_open(), self.state.model.active) {
                    Some(action) => self.update(Message::Action(action)),
                    None => Task::none(),
                }
            }
            Message::View(ViewEvent::SystemInfo(info)) => {
                tracing::info!(
                    backend = %info.graphics_backend,
                    adapter = %info.graphics_adapter,
                    os = ?info.system_name,
                    os_version = ?info.system_short_version,
                    cpu = %info.cpu_brand,
                    cpu_cores = ?info.cpu_cores,
                    "iced renderer initialized"
                );
                Task::none()
            }
        }
    }

    fn run_effects(&mut self, effects: Vec<Effect>) -> Task<Message> {
        Task::batch(effects.into_iter().map(|effect| match effect {
            Effect::Ui(ui) => self.run_ui_effect(ui),
            other => services::run(other),
        }))
    }

    fn run_ui_effect(&mut self, effect: UiEffect) -> Task<Message> {
        let row_h = self.state.config.row_height.max(1.0);
        match effect {
            UiEffect::ScrollToTop(pane) => {
                self.viewports[pane_slot(pane)].offset_y = 0.0;
                operation::scroll_to(
                    view::file_list::scroll_id(pane),
                    operation::AbsoluteOffset {
                        x: None,
                        y: Some(0.0),
                    },
                )
            }
            UiEffect::EnsureCursorVisible(pane) => {
                let cursor = self.state.pane(pane).cursor_index;
                let vp = self.viewports[pane_slot(pane)];
                match crate::widgets::virtual_list::scroll_to_reveal(
                    cursor,
                    row_h,
                    vp.offset_y,
                    vp.height,
                ) {
                    Some(y) => operation::scroll_to(
                        view::file_list::scroll_id(pane),
                        operation::AbsoluteOffset {
                            x: None,
                            y: Some(y),
                        },
                    ),
                    None => Task::none(),
                }
            }
        }
    }

    fn title(&self) -> String {
        let p = self.state.model.active_pane();
        format!("RustCommander — {}", p.current_path().display_path())
    }

    fn theme(&self) -> Theme {
        match self.state.config.theme {
            ThemeMode::Dark => Theme::Dark,
            ThemeMode::Light => Theme::Light,
        }
    }
}

pub(crate) fn pane_slot(pane: PaneId) -> usize {
    match pane {
        PaneId::Left => 0,
        PaneId::Right => 1,
    }
}

/// Start the iced event loop. Blocks until the window closes.
pub fn run(init: StateInit, launch: LaunchOptions) -> iced::Result {
    let mut app = iced::application(move || App::boot(init.clone()), App::update, view::root)
        .title(App::title)
        .theme(App::theme)
        .style(theme::app_style)
        .subscription(subscriptions::all)
        .window(window::Settings {
            size: launch.size,
            // Maximized is applied before the window becomes visible -> no small-window flash.
            maximized: launch.maximized,
            min_size: Some(Size::new(640.0, 400.0)),
            ..window::Settings::default()
        })
        .antialiasing(true);
    if let Some(font) = launch.ui_font {
        app = app.default_font(iced::Font::with_name(font));
    }
    app.run()
}
