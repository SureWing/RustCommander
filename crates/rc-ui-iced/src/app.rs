//! iced application glue: boot / update / view / subscription / theme + Effect executor.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use flume::Receiver;
use iced::widget::operation;
use iced::{clipboard, keyboard, window, Size, Task, Theme};
use rc_core::{DirectoryWatcher, PaneId, ThemeMode, TransferControl, TransferStatus, WatchEvent};
use rc_platform::InstanceMessage;
use rc_vfs::{FileEntry, VfsPath};

use crate::message::{Message, ViewEvent};
use crate::state::{
    reducer, AppState, BackendEvent, Effect, ModalFocusTarget, ModalState, StateInit, UiAction,
    UiEffect, WorkerKey,
};
use crate::widgets::icon::IconCache;
use crate::{keymap, platform, services, subscriptions, theme, view};

pub use crate::state::StateInit as BootConfig;

/// Process-level launch knobs decided by `rc-app-iced` before the event loop starts.
#[derive(Debug)]
pub struct LaunchOptions {
    pub maximized: bool,
    pub size: Size,
    pub position: Option<iced::Point>,
    /// Leaked `'static` font family name (iced fonts need `&'static str`).
    pub ui_font: Option<&'static str>,
    pub incoming_rx: Option<std::sync::mpsc::Receiver<InstanceMessage>>,
}

/// Per-pane scroll bookkeeping needed for list virtualization (view-only).
#[derive(Debug, Default, Clone, Copy)]
pub struct ListViewport {
    pub offset_y: f32,
    pub height: f32,
}

pub struct App {
    pub state: AppState,
    pub viewports: [ListViewport; 2],
    pub icon_cache: IconCache,
    pub current_modifiers: keyboard::Modifiers,
    pub last_cursor: crate::state::Point2,
    pub renderer_info: Option<String>,
    cancel_flags: HashMap<WorkerKey, Arc<AtomicBool>>,
    transfer_controls: HashMap<u64, TransferControl>,
    watcher: Option<DirectoryWatcher>,
    watcher_rx: Option<Receiver<WatchEvent>>,
    incoming_rx: Option<std::sync::mpsc::Receiver<InstanceMessage>>,
}

impl App {
    fn boot(
        init: StateInit,
        incoming_rx: Option<std::sync::mpsc::Receiver<InstanceMessage>>,
    ) -> (Self, Task<Message>) {
        let mut app = Self {
            state: AppState::new(init),
            viewports: [ListViewport::default(); 2],
            icon_cache: IconCache::default(),
            current_modifiers: keyboard::Modifiers::empty(),
            last_cursor: crate::state::Point2::new(240.0, 180.0),
            renderer_info: None,
            cancel_flags: HashMap::new(),
            transfer_controls: HashMap::new(),
            watcher: None,
            watcher_rx: None,
            incoming_rx,
        };
        let effects = reducer::boot(&mut app.state);
        let task = app.run_effects(effects);
        let sysinfo_task = iced::system::information()
            .map(|info| Message::View(ViewEvent::SystemInfo(Box::new(info))));
        (app, Task::batch([task, sysinfo_task]))
    }

    pub fn has_background_receivers(&self) -> bool {
        self.watcher_rx.is_some() || self.incoming_rx.is_some()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Action(UiAction::PauseOrResumeTransfer) => {
                if let Some(act) = &mut self.state.transfer.active {
                    if let Some(ctrl) = self.transfer_controls.get(&act.job_id) {
                        if ctrl.is_paused() {
                            ctrl.resume();
                            act.progress.status = TransferStatus::Running;
                        } else {
                            ctrl.pause();
                            act.progress.status = TransferStatus::Paused;
                        }
                    }
                }
                Task::none()
            }
            Message::Action(mut action) => {
                // Inject live pointer position for menus & drag gestures when triggered from view.
                match &mut action {
                    UiAction::OpenContextMenu { position, .. }
                    | UiAction::OpenSendToMenu { position, .. } => {
                        *position = self.last_cursor;
                    }
                    UiAction::GesturePressRow { origin, .. }
                    | UiAction::GestureStartTabDrag { origin, .. } => {
                        *origin = self.last_cursor;
                    }
                    UiAction::GesturePressBlank {
                        pane,
                        origin,
                        origin_content_y,
                        ..
                    } => {
                        *origin = self.last_cursor;
                        let slot = pane_slot(*pane);
                        if let Some(cy) = crate::state::layout::content_y_for_pane(
                            &self.state,
                            *pane,
                            self.last_cursor,
                            self.viewports[slot].offset_y,
                        ) {
                            *origin_content_y = cy;
                        }
                    }
                    UiAction::GestureMove {
                        position,
                        content_y,
                        modifiers,
                    } => {
                        self.last_cursor = *position;
                        if content_y.is_none() {
                            if let crate::state::GestureState::Marquee { pane, .. }
                            | crate::state::GestureState::PressingBlank { pane, .. } =
                                &self.state.gesture
                            {
                                let slot = pane_slot(*pane);
                                *content_y = crate::state::layout::content_y_for_pane(
                                    &self.state,
                                    *pane,
                                    *position,
                                    self.viewports[slot].offset_y,
                                );
                            }
                        }
                        let pos = *position;
                        let mods = *modifiers;
                        let mut effects = reducer::reduce(&mut self.state, action);
                        if matches!(
                            self.state.gesture,
                            crate::state::GestureState::Dragging { .. }
                        ) {
                            let target = crate::state::layout::hit_test_drop_target(
                                &self.state,
                                pos,
                                [self.viewports[0].offset_y, self.viewports[1].offset_y],
                            );
                            effects.extend(reducer::reduce(
                                &mut self.state,
                                UiAction::GestureHoverDrop {
                                    target,
                                    modifiers: mods,
                                },
                            ));
                        }
                        return self.run_effects(effects);
                    }
                    _ => {}
                }
                let effects = reducer::reduce(&mut self.state, action);
                self.run_effects(effects)
            }
            Message::Backend(event) => {
                if let BackendEvent::NativeIconReady { key, data } = &event {
                    self.icon_cache.insert_data(key.clone(), data.clone());
                    return Task::none();
                }
                if let BackendEvent::Transfer {
                    job_id,
                    event: crate::state::event::TransferEventMsg::Finished(_),
                } = &event
                {
                    self.transfer_controls.remove(job_id);
                }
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
            Message::View(ViewEvent::Keyboard(event)) => self.handle_global_key(event),
            Message::View(ViewEvent::Mouse(event)) => self.handle_mouse_event(event),
            Message::View(ViewEvent::Window(event)) => self.handle_window_event(event),
            Message::View(ViewEvent::SystemInfo(info)) => {
                let summary = format!("{} ({})", info.graphics_backend, info.graphics_adapter);
                tracing::info!(
                    backend = %info.graphics_backend,
                    adapter = %info.graphics_adapter,
                    os = ?info.system_name,
                    os_version = ?info.system_short_version,
                    cpu = %info.cpu_brand,
                    cpu_cores = ?info.cpu_cores,
                    "iced renderer initialized"
                );
                self.renderer_info = Some(summary);
                Task::none()
            }
            Message::View(ViewEvent::DriveTick) => self.run_effects(vec![Effect::LoadDrives]),
            Message::View(ViewEvent::PollChannels) => self.poll_background_channels(),
        }
    }

    fn handle_global_key(&mut self, event: keyboard::Event) -> Task<Message> {
        match &event {
            keyboard::Event::ModifiersChanged(m) => {
                self.current_modifiers = *m;
                return Task::none();
            }
            keyboard::Event::KeyPressed { modifiers, .. }
            | keyboard::Event::KeyReleased { modifiers, .. } => {
                self.current_modifiers = *modifiers;
            }
        }

        if self.state.modal.is_open() {
            return Task::none();
        }

        let active = self.state.model.active;
        if keymap::is_close_tab_shortcut(&event) {
            let idx = self.state.pane(active).tabs.active_index();
            return self.update(Message::Action(UiAction::RequestCloseTab {
                pane: active,
                index: idx,
            }));
        }

        let is_drives = matches!(self.state.pane(active).current_path(), VfsPath::Drives);
        let qf_nonempty = !self.state.pane(active).quick_filter().is_empty();
        match keymap::map_key(&event, active, is_drives, qf_nonempty, &self.state.keymap) {
            Some(action) => self.update(Message::Action(action)),
            None => Task::none(),
        }
    }

    fn handle_mouse_event(&mut self, event: iced::mouse::Event) -> Task<Message> {
        match event {
            iced::mouse::Event::CursorMoved { position } => {
                let pt = crate::state::Point2::new(position.x, position.y);
                self.last_cursor = pt;
                if !self.state.gesture.is_idle() {
                    let modifiers = rc_core::DragModifiers {
                        shift: self.current_modifiers.shift(),
                        ctrl: self.current_modifiers.command(),
                    };
                    return self.update(Message::Action(UiAction::GestureMove {
                        position: pt,
                        content_y: None,
                        modifiers,
                    }));
                }
                Task::none()
            }
            iced::mouse::Event::ButtonReleased(
                iced::mouse::Button::Left | iced::mouse::Button::Right,
            ) => {
                if !self.state.gesture.is_idle() {
                    let modifiers = rc_core::DragModifiers {
                        shift: self.current_modifiers.shift(),
                        ctrl: self.current_modifiers.command(),
                    };
                    return self.update(Message::Action(UiAction::GestureRelease {
                        position: self.last_cursor,
                        modifiers,
                    }));
                }
                Task::none()
            }
            _ => Task::none(),
        }
    }

    fn handle_window_event(&mut self, event: window::Event) -> Task<Message> {
        match event {
            window::Event::Resized(size) => {
                let effects = reducer::reduce(
                    &mut self.state,
                    UiAction::WindowResized {
                        width: size.width,
                        height: size.height,
                    },
                );
                self.run_effects(effects)
            }
            window::Event::Moved(pt) => {
                let effects =
                    reducer::reduce(&mut self.state, UiAction::WindowMoved { x: pt.x, y: pt.y });
                self.run_effects(effects)
            }
            window::Event::Unfocused => {
                self.current_modifiers = keyboard::Modifiers::empty();
                let effects = reducer::reduce(&mut self.state, UiAction::WindowUnfocused);
                self.run_effects(effects)
            }
            window::Event::FileDropped(path) => {
                let target_dir = self
                    .state
                    .model
                    .active_pane()
                    .current_path()
                    .as_local()
                    .map(PathBuf::from);
                if let Some(dst) = target_dir {
                    let effects = reducer::reduce(
                        &mut self.state,
                        UiAction::ExternalFilesDropped {
                            paths: vec![path],
                            target_dir: dst,
                        },
                    );
                    self.run_effects(effects)
                } else {
                    Task::none()
                }
            }
            window::Event::CloseRequested => {
                let effects = reducer::reduce(&mut self.state, UiAction::WindowCloseRequested);
                self.run_effects(effects)
            }
            _ => Task::none(),
        }
    }

    fn poll_background_channels(&mut self) -> Task<Message> {
        let mut effects = Vec::new();
        if let Some(rx) = &self.watcher_rx {
            while let Ok(ev) = rx.try_recv() {
                let WatchEvent::Changed(path) = ev;
                effects.extend(reducer::apply(
                    &mut self.state,
                    BackendEvent::FsChanged(path),
                ));
            }
        }
        let mut incoming_msgs = Vec::new();
        if let Some(rx) = &self.incoming_rx {
            while let Ok(msg) = rx.try_recv() {
                incoming_msgs.push(msg);
            }
        }
        for msg in incoming_msgs {
            effects.extend(reducer::apply(
                &mut self.state,
                BackendEvent::IncomingInstance(msg),
            ));
        }
        if effects.is_empty() {
            Task::none()
        } else {
            self.run_effects(effects)
        }
    }

    fn run_effects(&mut self, effects: Vec<Effect>) -> Task<Message> {
        let mut tasks = Vec::with_capacity(effects.len());
        for effect in effects {
            let task = match effect {
                Effect::Ui(ui) => self.run_ui_effect(ui),
                Effect::LoadDir {
                    pane,
                    generation,
                    path,
                    include_hidden,
                } => {
                    let virtual_entries: Option<Vec<FileEntry>> = match &path {
                        VfsPath::VirtualList { id, .. } => self.state.virtual_lists.get(id),
                        _ => None,
                    };
                    let req_path = path.clone();
                    Task::perform(
                        services::fs::load_dir(path, include_hidden, virtual_entries),
                        move |result| {
                            Message::Backend(BackendEvent::DirLoaded {
                                pane,
                                generation,
                                path: req_path.clone(),
                                result,
                            })
                        },
                    )
                }
                Effect::LoadDrives => Task::perform(services::fs::load_drives(), |drives| {
                    Message::Backend(BackendEvent::DrivesLoaded(drives))
                }),
                Effect::WatchDirs(dirs) => {
                    self.sync_watcher(&dirs);
                    Task::none()
                }
                Effect::OpenWithSystem(path) => {
                    Task::perform(services::fs::open_with_system(path), |res| {
                        Message::Backend(BackendEvent::OpenFinished(res))
                    })
                }
                Effect::OpenUrl(url) => Task::perform(services::fs::open_url(url), |res| {
                    Message::Backend(BackendEvent::OpenFinished(res))
                }),
                Effect::OpenTerminal(dir) => {
                    let custom = self.state.config.custom_terminal.clone();
                    Task::perform(services::fs::open_terminal(dir, custom), |res| {
                        Message::Backend(BackendEvent::OpenFinished(res))
                    })
                }
                Effect::RevealInSystem(path) => {
                    Task::perform(services::fs::reveal_in_system(path), |res| {
                        Message::Backend(BackendEvent::OpenFinished(res))
                    })
                }
                Effect::RenameItem {
                    pane,
                    target,
                    new_name,
                } => {
                    let old_path = target.clone();
                    let new_path = target
                        .parent()
                        .map(|p| p.join(&new_name))
                        .unwrap_or_else(|| target.clone());
                    Task::perform(services::fs::rename_item(target, new_name), move |res| {
                        Message::Backend(BackendEvent::RenameFinished {
                            pane,
                            old_path: old_path.clone(),
                            new_path: res.as_ref().cloned().unwrap_or_else(|_| new_path.clone()),
                            result: res.map(|_| ()),
                        })
                    })
                }
                Effect::CreateItem {
                    pane,
                    parent,
                    name,
                    is_dir,
                } => {
                    let created_fallback = parent.join(&name);
                    Task::perform(
                        services::fs::create_item(parent, name, is_dir),
                        move |res| {
                            Message::Backend(BackendEvent::CreateItemFinished {
                                pane,
                                created_path: res
                                    .as_ref()
                                    .cloned()
                                    .unwrap_or_else(|_| created_fallback.clone()),
                                is_dir,
                                result: res.map(|_| ()),
                            })
                        },
                    )
                }
                Effect::DeletePaths {
                    pane,
                    paths,
                    permanent,
                } => {
                    let paths_c = paths.clone();
                    Task::perform(
                        services::fs::delete_paths(paths, permanent),
                        move |(message, is_error)| {
                            Message::Backend(BackendEvent::DeleteFinished {
                                pane,
                                paths: paths_c.clone(),
                                message,
                                is_error,
                            })
                        },
                    )
                }
                Effect::PruneCutPaths(candidates) => {
                    Task::perform(services::fs::prune_cut_paths(candidates), |stale| {
                        Message::Backend(BackendEvent::PruneCutPaths(stale))
                    })
                }
                Effect::CopyToClipboard { paths, op } => {
                    let count = paths.len();
                    Task::perform(services::fs::write_clipboard(paths, op), move |res| {
                        Message::Backend(BackendEvent::ClipboardWritten { count, result: res })
                    })
                }
                Effect::ReadClipboardAndPaste { dst_dir } => {
                    Task::perform(services::fs::read_clipboard(), move |res| {
                        Message::Backend(BackendEvent::ClipboardPasted {
                            dst_dir: dst_dir.clone(),
                            result: res,
                        })
                    })
                }
                Effect::CopyTextToClipboard(text) => clipboard::write(text),
                Effect::StartTransfer {
                    job_id,
                    kind,
                    sources,
                    dst_dir,
                } => {
                    let ctrl = TransferControl::new();
                    self.transfer_controls.insert(job_id, ctrl.clone());
                    services::transfer::run_transfer(job_id, kind, sources, dst_dir, ctrl)
                }
                Effect::RespondConflict { respond, decision } => {
                    let _ = respond.send(decision);
                    Task::none()
                }
                Effect::StartCompressZip {
                    generation,
                    sources,
                    output_zip,
                    target_dir,
                } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::Archive);
                    services::archive::run_compress_zip(
                        generation, sources, output_zip, target_dir, cancel,
                    )
                }
                Effect::StartExtractArchive {
                    generation,
                    archive_path,
                    dest_dir,
                    format,
                } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::Archive);
                    services::archive::run_extract_archive(
                        generation,
                        archive_path,
                        dest_dir,
                        format,
                        cancel,
                    )
                }
                Effect::StartSearch {
                    generation,
                    query,
                    everything_instance,
                } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::Search);
                    services::search::run_search(generation, query, everything_instance, cancel)
                }
                Effect::StartQuickJump {
                    generation,
                    query,
                    scope,
                    current_dir,
                    everything_instance,
                    hotlist_paths,
                    recent_paths,
                } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::QuickJump);
                    services::search::run_quick_jump(
                        services::search::QuickJumpRequest {
                            generation,
                            query,
                            scope,
                            current_dir,
                            everything_instance,
                            hotlist_paths,
                            recent_paths,
                        },
                        cancel,
                    )
                }
                Effect::StartFolderSize {
                    generation,
                    targets,
                } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::FolderSize);
                    services::folder_size::run_folder_size(generation, targets, cancel)
                }
                Effect::MeasurePropsFolder { generation, path } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::PropsMeasure);
                    services::folder_size::run_props_measure(generation, path, cancel)
                }
                Effect::RequestNativeIcons(items) => {
                    let pending: Vec<_> = items
                        .into_iter()
                        .filter(|(k, _, _, _)| !self.icon_cache.contains(k))
                        .collect();
                    services::icons::request_icons(pending)
                }
                Effect::OpenSendToMenu {
                    pane,
                    paths,
                    position,
                } => Task::perform(services::fs::list_sendto(), move |targets| {
                    Message::Backend(BackendEvent::SendToTargetsLoaded {
                        pane,
                        paths: paths.clone(),
                        targets,
                        position,
                    })
                }),
                Effect::InvokeSendTo { target, paths } => Task::perform(
                    services::fs::invoke_sendto(target, paths),
                    |(message, is_error)| {
                        Message::Backend(BackendEvent::SendToDone { message, is_error })
                    },
                ),
                Effect::OpenSendToFolder => {
                    Task::perform(services::fs::open_sendto_folder(), |res| {
                        Message::Backend(BackendEvent::OpenFinished(res))
                    })
                }
                Effect::CheckDefaultFm => {
                    Task::perform(services::fs::check_default_fm(), |active| {
                        Message::Backend(BackendEvent::DefaultFmStatus {
                            active,
                            message: None,
                            is_error: false,
                        })
                    })
                }
                Effect::EnableDefaultFm => Task::perform(
                    services::fs::enable_default_fm(),
                    |(active, message, is_error)| {
                        Message::Backend(BackendEvent::DefaultFmStatus {
                            active,
                            message,
                            is_error,
                        })
                    },
                ),
                Effect::RestoreDefaultFm => Task::perform(
                    services::fs::restore_default_fm(),
                    |(active, message, is_error)| {
                        Message::Backend(BackendEvent::DefaultFmStatus {
                            active,
                            message,
                            is_error,
                        })
                    },
                ),
                Effect::NativeContextMenu {
                    paths,
                    bg_dir,
                    extended_verbs,
                } => platform::show_native_context_menu(paths, bg_dir, extended_verbs),
                Effect::NativeProperties(paths) => platform::show_native_properties(paths),
                Effect::StartExternalDrag(paths) => platform::start_external_drag(paths),
                Effect::BringWindowToFront => platform::bring_to_front(),
                Effect::PersistState {
                    paths,
                    config,
                    hotlist,
                    keymap,
                    tabs,
                } => Task::perform(
                    services::persist::persist_all(paths, *config, *hotlist, *keymap, *tabs),
                    |res| Message::Backend(BackendEvent::PersistFinished(res)),
                ),
                Effect::ScheduleToastClear { token, delay_ms } => Task::perform(
                    async move {
                        tokio::time::sleep(Duration::from_millis(delay_ms)).await;
                        token
                    },
                    |tok| Message::Backend(BackendEvent::ToastClear { token: tok }),
                ),
                Effect::CancelWorker(key) => {
                    self.cancel_worker(key);
                    Task::none()
                }
                Effect::SetTabColorHint(_) => Task::none(),
            };
            tasks.push(task);
        }
        Task::batch(tasks)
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
            UiEffect::Focus(target) => match target {
                ModalFocusTarget::ModalTextInput => {
                    operation::focus(view::modals::modal_text_input_id())
                }
                ModalFocusTarget::QuickJumpInput => {
                    operation::focus(view::modals::quick_jump_input_id())
                }
                ModalFocusTarget::SearchNameInput => {
                    operation::focus(view::modals::search_name_input_id())
                }
                ModalFocusTarget::QuickFilterInput => {
                    operation::focus(view::file_list::quick_filter_id(self.state.model.active))
                }
                ModalFocusTarget::MainWindow => Task::none(),
            },
            UiEffect::SelectRange {
                target: ModalFocusTarget::ModalTextInput,
                start,
                end,
            } => operation::select_range(view::modals::modal_text_input_id(), start, end),
            UiEffect::SelectRange { .. } => Task::none(),
            UiEffect::Quit => window::oldest().then(|id| match id {
                Some(id) => window::close(id),
                None => iced::exit(),
            }),
        }
    }

    fn reset_cancel_flag(&mut self, key: WorkerKey) -> Arc<AtomicBool> {
        if let Some(prev) = self.cancel_flags.remove(&key) {
            prev.store(true, Ordering::SeqCst);
        }
        let next = Arc::new(AtomicBool::new(false));
        self.cancel_flags.insert(key, Arc::clone(&next));
        next
    }

    fn cancel_worker(&mut self, key: WorkerKey) {
        if let WorkerKey::Transfer(job_id) = key {
            if let Some(ctrl) = self.transfer_controls.get(&job_id) {
                ctrl.cancel();
            }
            return;
        }
        if let Some(flag) = self.cancel_flags.remove(&key) {
            flag.store(true, Ordering::SeqCst);
        }
    }

    fn sync_watcher(&mut self, dirs: &[PathBuf]) {
        if self.watcher.is_none() {
            if let Ok((w, rx)) = DirectoryWatcher::new(Duration::from_millis(150)) {
                self.watcher = Some(w);
                self.watcher_rx = Some(rx);
            }
        }
        if let Some(w) = &mut self.watcher {
            w.set_watched_dirs(dirs.to_vec());
        }
    }

    fn title(&self) -> String {
        let p = self.state.model.active_pane();
        let prefix = if matches!(self.state.modal, ModalState::Conflict { .. }) {
            "[Conflict] "
        } else {
            ""
        };
        format!(
            "{prefix}RustCommander — {}",
            p.current_path().display_path()
        )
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
pub fn run(init: StateInit, mut launch: LaunchOptions) -> iced::Result {
    let incoming_rx = std::sync::Mutex::new(launch.incoming_rx.take());
    let mut app = iced::application(
        move || {
            let rx = incoming_rx.lock().ok().and_then(|mut g| g.take());
            App::boot(init.clone(), rx)
        },
        App::update,
        view::root,
    )
    .title(App::title)
    .theme(App::theme)
    .style(theme::app_style)
    .subscription(subscriptions::all)
    .window(window::Settings {
        size: launch.size,
        position: launch
            .position
            .map(window::Position::Specific)
            .unwrap_or(window::Position::Centered),
        // Maximized is applied before the window becomes visible -> no small-window flash.
        maximized: launch.maximized,
        min_size: Some(Size::new(640.0, 420.0)),
        exit_on_close_request: false,
        ..window::Settings::default()
    })
    .antialiasing(true);
    if let Some(font) = launch.ui_font {
        app = app.default_font(iced::Font::with_name(font));
    }
    app.run()
}
