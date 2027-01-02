//! iced application glue: boot / update / view / subscription / theme + Effect executor.

use std::collections::{HashMap, HashSet};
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
    /// Horizontal scroll offset of the rows scroller.
    pub offset_x: f32,
    /// Horizontal offset currently applied to the sticky header scroller.
    pub header_offset_x: f32,
    pub height: f32,
}

pub struct App {
    pub state: AppState,
    pub viewports: [ListViewport; 2],
    pub icon_cache: IconCache,
    pub current_modifiers: keyboard::Modifiers,
    pub last_cursor: crate::state::Point2,
    /// Whether `last_cursor` reflects a real, recent pointer position inside
    /// the window. iced 0.14 delivers no position for external file drops, so
    /// the drop target can only be derived from the pointer position when it
    /// is still trustworthy; otherwise the active pane is used.
    cursor_known: bool,
    pub renderer_info: Option<String>,
    pub list_font: Option<iced::Font>,
    list_font_cache: HashMap<String, &'static str>,
    cancel_flags: HashMap<WorkerKey, Arc<AtomicBool>>,
    transfer_controls: HashMap<u64, TransferControl>,
    in_flight_icons: HashSet<String>,
    pending_file_drops: Vec<PathBuf>,
    watcher: Option<DirectoryWatcher>,
    watcher_rx: Option<Receiver<WatchEvent>>,
    incoming_rx: Option<std::sync::mpsc::Receiver<InstanceMessage>>,
}

impl App {
    fn boot(
        init: StateInit,
        initial_size: Size,
        incoming_rx: Option<std::sync::mpsc::Receiver<InstanceMessage>>,
    ) -> (Self, Task<Message>) {
        let mut state = AppState::new(init);
        if initial_size.width.is_finite() && initial_size.height.is_finite() {
            state.window_size = (initial_size.width, initial_size.height);
        }
        let mut app = Self {
            state,
            viewports: [ListViewport::default(); 2],
            icon_cache: IconCache::default(),
            current_modifiers: keyboard::Modifiers::empty(),
            last_cursor: crate::state::Point2::new(240.0, 180.0),
            cursor_known: false,
            renderer_info: None,
            list_font: None,
            list_font_cache: HashMap::new(),
            cancel_flags: HashMap::new(),
            transfer_controls: HashMap::new(),
            in_flight_icons: HashSet::new(),
            pending_file_drops: Vec::new(),
            watcher: None,
            watcher_rx: None,
            incoming_rx,
        };
        app.sync_list_font();
        let effects = reducer::boot(&mut app.state);
        let task = app.run_effects(effects);
        let sysinfo_task = iced::system::information()
            .map(|info| Message::View(ViewEvent::SystemInfo(Box::new(info))));
        (app, Task::batch([task, sysinfo_task]))
    }

    pub fn has_background_receivers(&self) -> bool {
        self.watcher_rx.is_some() || self.incoming_rx.is_some()
    }

    pub fn has_pending_file_drops(&self) -> bool {
        !self.pending_file_drops.is_empty()
    }

    fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Action(UiAction::PauseOrResumeTransfer) => {
                if let Some(act) = &mut self.state.transfer.active {
                    if let Some(ctrl) = self.transfer_controls.get(&act.job_id) {
                        if ctrl.is_paused() {
                            ctrl.resume();
                            if act.progress.status == TransferStatus::Paused {
                                act.progress.status = TransferStatus::Running;
                            }
                        } else {
                            ctrl.pause();
                            if act.progress.status == TransferStatus::Running {
                                act.progress.status = TransferStatus::Paused;
                            }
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
                    UiAction::GestureStartSplitResize { origin_x, origin_y } => {
                        *origin_x = self.last_cursor.x;
                        *origin_y = self.last_cursor.y;
                    }
                    UiAction::GestureStartColumnResize { origin_x, .. }
                    | UiAction::GestureStartColumnDrag { origin_x, .. } => {
                        *origin_x = self.last_cursor.x;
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
                        } else if matches!(
                            self.state.gesture,
                            crate::state::GestureState::DraggingTab { active: true, .. }
                        ) {
                            let hover_tab = crate::state::layout::hit_test_tab(&self.state, pos);
                            effects.extend(reducer::reduce(
                                &mut self.state,
                                UiAction::GestureHoverTab(hover_tab),
                            ));
                        }
                        return self.run_effects(effects);
                    }
                    _ => {}
                }
                let effects = reducer::reduce(&mut self.state, action);
                self.sync_list_font();
                self.run_effects(effects)
            }
            Message::Backend(event) => {
                if let BackendEvent::NativeIconReady { key, data } = &event {
                    self.in_flight_icons.remove(key);
                    self.icon_cache.insert_data(key.clone(), data.clone());
                    return Task::none();
                }
                if let BackendEvent::NativeIconFailed { key } = &event {
                    self.in_flight_icons.remove(key);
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
                self.sync_list_font();
                self.run_effects(effects)
            }
            Message::View(ViewEvent::ListScrolled {
                pane,
                offset_x,
                offset_y,
                viewport_height,
            }) => {
                let vp = &mut self.viewports[pane_slot(pane)];
                vp.offset_y = offset_y;
                vp.offset_x = offset_x;
                vp.height = viewport_height;
                // Keep the sticky column header aligned with the rows below it.
                // The epsilon avoids a feedback loop between the two scrollers.
                let delta = (vp.header_offset_x - offset_x).abs();
                if delta > 0.5 {
                    vp.header_offset_x = offset_x;
                    operation::scroll_to(
                        view::file_list::header_scroll_id(pane),
                        operation::AbsoluteOffset {
                            x: Some(offset_x),
                            y: None,
                        },
                    )
                } else {
                    Task::none()
                }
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
            Message::View(ViewEvent::FlushFileDrops) => self.flush_file_drops(),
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
        if keymap::is_close_tab_shortcut(&event, &self.state.keymap) {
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
                self.cursor_known = true;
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
            iced::mouse::Event::CursorLeft => {
                // The pointer is no longer over the window: any remembered
                // position is now meaningless for drop-target resolution.
                self.cursor_known = false;
                if !self.state.gesture.is_idle() {
                    let modifiers = rc_core::DragModifiers {
                        shift: self.current_modifiers.shift(),
                        ctrl: self.current_modifiers.command(),
                    };
                    return self.update(Message::Action(UiAction::GestureCursorLeftWindow(
                        modifiers,
                    )));
                }
                Task::none()
            }
            iced::mouse::Event::ButtonReleased(
                btn @ (iced::mouse::Button::Left | iced::mouse::Button::Right),
            ) => {
                if !self.state.gesture.is_idle() {
                    let button = match btn {
                        iced::mouse::Button::Right => rc_core::DragButton::Right,
                        _ => rc_core::DragButton::Left,
                    };
                    let modifiers = rc_core::DragModifiers {
                        shift: self.current_modifiers.shift(),
                        ctrl: self.current_modifiers.command(),
                    };
                    return self.update(Message::Action(UiAction::GestureRelease {
                        position: self.last_cursor,
                        button,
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
                // Another app took the focus: the pointer position we remember
                // no longer tells us anything about where the user will drop.
                self.cursor_known = false;
                let effects = reducer::reduce(&mut self.state, UiAction::WindowUnfocused);
                self.run_effects(effects)
            }
            window::Event::FileHovered(_) => {
                // A drag is hovering over the window but no position is
                // reported: our remembered pointer position is stale.
                self.cursor_known = false;
                Task::none()
            }
            window::Event::FileDropped(path) => {
                self.pending_file_drops.push(path);
                Task::none()
            }
            window::Event::CloseRequested => {
                let effects = reducer::reduce(&mut self.state, UiAction::WindowCloseRequested);
                self.run_effects(effects)
            }
            _ => Task::none(),
        }
    }

    fn flush_file_drops(&mut self) -> Task<Message> {
        let paths = std::mem::take(&mut self.pending_file_drops);
        if paths.is_empty() {
            return Task::none();
        }
        // iced 0.14 does not report where an external drop happened, so the
        // pointer position is the only hint we have. When it is not
        // trustworthy (pointer left the window, another app took the focus,
        // or no move was ever seen) we deliberately fall back to the active
        // pane instead of guessing with a stale position - a stale hit test
        // could drop files into an unrelated subfolder of the other pane.
        let target_dir = if self.cursor_known {
            crate::state::layout::hit_test_drop_target(
                &self.state,
                self.last_cursor,
                [self.viewports[0].offset_y, self.viewports[1].offset_y],
            )
            .map(|t| t.dir().clone())
        } else {
            None
        }
        .or_else(|| {
            self.state
                .model
                .active_pane()
                .current_path()
                .as_local()
                .map(PathBuf::from)
        });
        if let Some(dst) = target_dir {
            let effects = reducer::reduce(
                &mut self.state,
                UiAction::ExternalFilesDropped {
                    paths,
                    target_dir: dst,
                },
            );
            self.run_effects(effects)
        } else {
            Task::none()
        }
    }

    fn poll_background_channels(&mut self) -> Task<Message> {
        let mut effects = Vec::new();
        let mut watcher_disconnected = false;
        if let Some(rx) = &self.watcher_rx {
            loop {
                match rx.try_recv() {
                    Ok(WatchEvent::Changed(path)) => {
                        effects.extend(reducer::apply(
                            &mut self.state,
                            BackendEvent::FsChanged(path),
                        ));
                    }
                    Err(flume::TryRecvError::Empty) => break,
                    Err(flume::TryRecvError::Disconnected) => {
                        watcher_disconnected = true;
                        break;
                    }
                }
            }
        }
        if watcher_disconnected {
            tracing::warn!("directory watcher channel disconnected");
            self.watcher_rx = None;
            self.watcher = None;
        }

        let mut incoming_msgs = Vec::new();
        let mut ipc_disconnected = false;
        if let Some(rx) = &self.incoming_rx {
            loop {
                match rx.try_recv() {
                    Ok(msg) => incoming_msgs.push(msg),
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        ipc_disconnected = true;
                        break;
                    }
                }
            }
        }
        if ipc_disconnected {
            tracing::warn!("single-instance IPC channel disconnected");
            self.incoming_rx = None;
        }

        let mut tasks = Vec::new();
        for msg in incoming_msgs {
            tasks.push(Task::perform(
                services::fs::resolve_incoming_instance(msg),
                Message::Backend,
            ));
        }
        if !effects.is_empty() {
            tasks.push(self.run_effects(effects));
        }
        if tasks.is_empty() {
            Task::none()
        } else {
            Task::batch(tasks)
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
                } => Task::perform(
                    services::fs::delete_paths(paths, permanent),
                    move |(succeeded, message, is_error)| {
                        Message::Backend(BackendEvent::DeleteFinished {
                            pane,
                            succeeded,
                            message,
                            is_error,
                        })
                    },
                ),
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
                    target_dir,
                } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::Archive);
                    services::archive::run_compress_zip(generation, sources, target_dir, cancel)
                }
                Effect::StartExtractArchive {
                    generation,
                    archive_path,
                    refresh_dir,
                    into_subfolder,
                    locale,
                    format,
                } => {
                    let cancel = self.reset_cancel_flag(WorkerKey::Archive);
                    services::archive::run_extract_archive(
                        generation,
                        archive_path,
                        refresh_dir,
                        into_subfolder,
                        locale,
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
                        .filter(|(k, _, _, _)| {
                            !self.icon_cache.contains(k) && self.in_flight_icons.insert(k.clone())
                        })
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
                    services::fs::invoke_sendto_app(target, paths),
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
                            active: Some(active),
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
                Effect::NativeProperties { pane, paths } => {
                    platform::show_native_properties(pane, paths)
                }
                Effect::StartExternalDrag { paths, allow_move } => {
                    platform::start_external_drag(paths, allow_move)
                }
                Effect::BringWindowToFront => platform::bring_to_front(),
                Effect::PersistState {
                    generation,
                    paths,
                    config,
                    hotlist,
                    keymap,
                    tabs,
                } => Task::perform(
                    services::persist::persist_all(paths, *config, *hotlist, *keymap, *tabs),
                    move |res| {
                        Message::Backend(BackendEvent::PersistFinished {
                            generation,
                            result: res,
                        })
                    },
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
            UiEffect::SwapViewports => {
                self.viewports.swap(0, 1);
                Task::none()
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
            UiEffect::Quit => iced::exit(),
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

    fn sync_list_font(&mut self) {
        // Avoid leaking intermediate keystrokes while the user is typing in Settings.
        if matches!(self.state.modal, ModalState::Settings(_)) {
            return;
        }
        let name = self.state.config.list_font_family.trim();
        if name.is_empty() {
            self.list_font = None;
            return;
        }
        let leaked = if let Some(&s) = self.list_font_cache.get(name) {
            s
        } else {
            let s: &'static str = Box::leak(name.to_string().into_boxed_str());
            self.list_font_cache.insert(name.to_string(), s);
            s
        };
        self.list_font = Some(iced::Font::with_name(leaked));
    }

    fn sync_watcher(&mut self, dirs: &[PathBuf]) {
        if self.watcher.is_none() {
            match DirectoryWatcher::new(Duration::from_millis(150)) {
                Ok((w, rx)) => {
                    self.watcher = Some(w);
                    self.watcher_rx = Some(rx);
                }
                Err(err) => {
                    tracing::warn!(error = %err, "failed to initialize directory watcher");
                }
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
    let launch_size = launch.size;
    let mut app = iced::application(
        move || {
            let rx = incoming_rx.lock().ok().and_then(|mut g| g.take());
            App::boot(init.clone(), launch_size, rx)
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
