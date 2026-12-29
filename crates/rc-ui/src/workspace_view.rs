use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use flume::{Receiver, Sender};
use gpui::{
    div, prelude::*, px, uniform_list, App, Context, Entity, ExternalPaths, FocusHandle, Focusable,
    Modifiers, MouseButton, NavigationDirection, Pixels, Point, SharedString, Subscription, Window,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::Icon;
use gpui_kit_assets::IconName;
use rc_core::{
    atomic_write_toml, calculate_folder_size, generate_copy_name, hits_to_virtual_entries,
    rename_stem_range, resolve_drop_intent, t, AppConfig, BuiltinSearchEngine, ConflictInfo,
    DirectoryWatcher, DragButton, DragModifiers, DropIntent, DropTargetKind, DualPaneModel,
    ExtensionColumnMode, HitTestMode, HotlistConfig, KeymapConfig, Locale, PaneId, PaneState,
    PaneTabManager, PersistedTabs, PortablePaths, SearchEvent, SearchHit, SearchQuery,
    SortDirection, SortField, SortSpec, SplitLayout, TabCloseResult, TabColor, TabLockMode,
    TextKey, ThemeMode, TransferControl, TransferEngine, TransferEvent, TransferJob, TransferKind,
    TransferProgress, TransferStatus, WatchEvent,
};
use rc_platform::{
    list_drives, open_default, read_file_clipboard, trash_paths, write_file_clipboard,
    ClipboardFiles, ClipboardOp, DriveInfo, EverythingClient, InstanceMessage,
};
use rc_vfs::{FileEntry, FileSystem, LocalFs, ReadDirOptions, VfsPath, VirtualListFs};

use crate::pane_view::{
    breadcrumb_segments, entry_icon_name, format_modified, format_size, tab_lock_badge,
    FileDragPayload,
};
use crate::theme::{sync_component_theme, tab_color_hsla, Palette};

#[derive(Debug)]
pub(crate) enum UiMessage {
    DirLoaded {
        pane: PaneId,
        expected_path: VfsPath,
        result: Result<Vec<FileEntry>, String>,
    },
    DrivesLoaded(Vec<DriveInfo>),
    FolderSizeReady {
        pane: PaneId,
        path: PathBuf,
        size: u64,
    },
    Transfer(TransferEvent),
    Search(SearchEvent),
    SearchEngineInfo {
        used_everything: bool,
    },
    FsChanged(PathBuf),
    IncomingInstancePaths(Vec<PathBuf>),
}

#[derive(Debug, Clone)]
pub(crate) enum ActiveModal {
    None,
    Conflict {
        info: ConflictInfo,
        respond: Sender<rc_core::ConflictDecision>,
        apply_to_all: bool,
    },
    Search {
        hits: Vec<SearchHit>,
        searching: bool,
        scanned: usize,
        matched: usize,
        case_sensitive: bool,
        use_regex: bool,
        include_subdirs: bool,
        used_everything: Option<bool>,
        error: Option<String>,
    },
    Settings {
        active_tab: usize, // 0 = fonts/theme, 1 = behavior/list, 2 = tools
    },
    Rename {
        pane: PaneId,
        target_path: PathBuf,
        is_dir: bool,
        stem_selected: bool,
    },
    NewItem {
        pane: PaneId,
        is_dir: bool,
    },
    AddressBar {
        pane: PaneId,
    },
    TabAlias {
        pane: PaneId,
        tab_index: usize,
        color: TabColor,
    },
    Hotlist,
    ContextMenu {
        pane: PaneId,
        target: Option<PathBuf>,
        tab_index: Option<usize>,
        position: Point<Pixels>,
    },
    RightDragMenu {
        sources: Vec<PathBuf>,
        target_dir: PathBuf,
    },
}

pub struct RustCommanderWorkspace {
    pub config: AppConfig,
    pub paths: PortablePaths,
    pub hotlist: HotlistConfig,
    pub keymap: KeymapConfig,
    pub model: DualPaneModel,
    pub virtual_lists: VirtualListFs,
    pub drives: Vec<DriveInfo>,
    pub persist_enabled: bool,
    pub(crate) focus_handle: FocusHandle,
    active_modifiers: Modifiers,
    rt: tokio::runtime::Handle,
    msg_tx: Sender<UiMessage>,
    msg_rx: Receiver<UiMessage>,
    _watcher: Option<DirectoryWatcher>,
    active_transfer: Option<(TransferProgress, TransferControl)>,
    next_job_id: u64,
    pub(crate) search_cancel: Option<Arc<AtomicBool>>,
    pub(crate) modal: ActiveModal,
    pub(crate) status_note: String,
    item_click_consumed_pos: Option<Point<Pixels>>,
    last_empty_click: Option<(PaneId, Instant, Point<Pixels>)>,
    last_item_click: Option<(PaneId, PathBuf, Instant)>,
    // Native IME-capable inputs (gpui-component)
    pub(crate) search_root_input: Entity<InputState>,
    pub(crate) search_name_input: Entity<InputState>,
    pub(crate) search_content_input: Entity<InputState>,
    pub(crate) modal_text_input: Entity<InputState>,
    pub(crate) quick_filter_input: Entity<InputState>,
    pub(crate) quick_filter_visible: bool,
    pub(crate) settings_ui_font_input: Entity<InputState>,
    pub(crate) settings_list_font_input: Entity<InputState>,
    pub(crate) settings_everything_input: Entity<InputState>,
    pub(crate) settings_terminal_input: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl Focusable for RustCommanderWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RustCommanderWorkspace {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mut config: AppConfig,
        paths: PortablePaths,
        hotlist: HotlistConfig,
        keymap: KeymapConfig,
        persisted_tabs: PersistedTabs,
        initial_left: Option<PathBuf>,
        initial_right: Option<PathBuf>,
        incoming_rx: Option<std::sync::mpsc::Receiver<InstanceMessage>>,
        persist_enabled: bool,
        rt: tokio::runtime::Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        config.clamp_metrics();
        sync_component_theme(config.theme, Some(window), cx);

        let default_dir = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
        let fallback_left = VfsPath::Local(initial_left.unwrap_or_else(|| default_dir.clone()));
        let fallback_right = VfsPath::Local(initial_right.unwrap_or(default_dir));

        let left_tabs = PaneTabManager::from_persisted(
            persisted_tabs.left,
            persisted_tabs.left_active,
            fallback_left,
        );
        let right_tabs = PaneTabManager::from_persisted(
            persisted_tabs.right,
            persisted_tabs.right_active,
            fallback_right,
        );
        let sort_spec = SortSpec {
            dirs_first: config.dirs_first,
            ..SortSpec::default()
        };
        let left = PaneState::new(left_tabs, sort_spec, config.show_hidden);
        let right = PaneState::new(right_tabs, sort_spec, config.show_hidden);
        let model = DualPaneModel::new(left, right, config.split_layout);

        let (msg_tx, msg_rx) = flume::unbounded();
        let watcher = match DirectoryWatcher::new(Duration::from_millis(150)) {
            Ok((w, wrx)) => {
                let tx = msg_tx.clone();
                std::thread::spawn(move || {
                    while let Ok(WatchEvent::Changed(dir)) = wrx.recv() {
                        let _ = tx.send(UiMessage::FsChanged(dir));
                    }
                });
                Some(w)
            }
            Err(e) => {
                tracing::warn!(error = %e, "directory watcher unavailable");
                None
            }
        };

        if let Some(rx) = incoming_rx {
            let tx = msg_tx.clone();
            std::thread::spawn(move || {
                while let Ok(msg) = rx.recv() {
                    let _ = tx.send(UiMessage::IncomingInstancePaths(msg.paths));
                }
            });
        }

        let locale = config.locale;
        let search_root_input = cx.new(|cx| InputState::new(window, cx));
        let search_name_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, TextKey::SearchNamePlaceholder))
        });
        let search_content_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, TextKey::SearchContentPlaceholder))
        });
        let modal_text_input = cx.new(|cx| InputState::new(window, cx));
        let quick_filter_input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t(locale, TextKey::QuickFilterPlaceholder))
        });
        let settings_ui_font_input = cx.new(|cx| InputState::new(window, cx));
        let settings_list_font_input = cx.new(|cx| InputState::new(window, cx));
        let settings_everything_input = cx.new(|cx| InputState::new(window, cx));
        let settings_terminal_input = cx.new(|cx| InputState::new(window, cx));

        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(
            &modal_text_input,
            window,
            |this, _state, ev: &InputEvent, window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.submit_modal(window, cx);
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &search_name_input,
            window,
            |this, _state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.start_search_from_inputs(cx);
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &search_content_input,
            window,
            |this, _state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.start_search_from_inputs(cx);
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &search_root_input,
            window,
            |this, _state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::PressEnter { .. }) {
                    this.start_search_from_inputs(cx);
                    cx.notify();
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &quick_filter_input,
            window,
            |this, state, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let q = state.read(cx).value().to_string();
                    this.model.active_pane_mut().set_quick_filter(q);
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => {
                    this.quick_filter_visible = false;
                    window.focus(&this.focus_handle, cx);
                    cx.notify();
                }
                _ => {}
            },
        ));
        subs.push(cx.subscribe_in(
            &settings_ui_font_input,
            window,
            |this, state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let v = state.read(cx).value().trim().to_string();
                    if !v.is_empty() {
                        this.config.ui_font_family = v;
                        cx.notify();
                    }
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &settings_list_font_input,
            window,
            |this, state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let v = state.read(cx).value().trim().to_string();
                    if !v.is_empty() {
                        this.config.list_font_family = v;
                        cx.notify();
                    }
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &settings_everything_input,
            window,
            |this, state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let v = state.read(cx).value().trim().to_string();
                    this.config.everything_instance = if v.is_empty() { None } else { Some(v) };
                }
            },
        ));
        subs.push(cx.subscribe_in(
            &settings_terminal_input,
            window,
            |this, state, ev: &InputEvent, _window, cx| {
                if matches!(ev, InputEvent::Change) {
                    let v = state.read(cx).value().trim().to_string();
                    this.config.custom_terminal = if v.is_empty() { None } else { Some(v) };
                }
            },
        ));

        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);

        let async_rx = msg_rx.clone();
        cx.spawn(async move |this, cx| {
            while let Ok(msg) = async_rx.recv_async().await {
                if this
                    .update(cx, |ws, cx| {
                        ws.handle_message(msg);
                        ws.drain_messages();
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();

        let mut this = Self {
            config,
            paths,
            hotlist,
            keymap,
            model,
            virtual_lists: VirtualListFs::new(),
            drives: Vec::new(),
            persist_enabled,
            focus_handle,
            active_modifiers: Modifiers::default(),
            rt,
            msg_tx,
            msg_rx,
            _watcher: watcher,
            active_transfer: None,
            next_job_id: 1,
            search_cancel: None,
            modal: ActiveModal::None,
            status_note: String::new(),
            item_click_consumed_pos: None,
            last_empty_click: None,
            last_item_click: None,
            search_root_input,
            search_name_input,
            search_content_input,
            modal_text_input,
            quick_filter_input,
            quick_filter_visible: false,
            settings_ui_font_input,
            settings_list_font_input,
            settings_everything_input,
            settings_terminal_input,
            _subscriptions: subs,
        };

        this.refresh_drives();
        this.reload_pane(PaneId::Left);
        this.reload_pane(PaneId::Right);
        this.sync_watched_dirs();
        this
    }

    fn drain_messages(&mut self) {
        while let Ok(msg) = self.msg_rx.try_recv() {
            self.handle_message(msg);
        }
    }

    fn handle_message(&mut self, msg: UiMessage) {
        match msg {
            UiMessage::DirLoaded {
                pane,
                expected_path,
                result,
            } => {
                let state = self.model.pane_mut(pane);
                if state.current_path() != &expected_path {
                    return;
                }
                state.is_loading = false;
                match result {
                    Ok(entries) => {
                        state.last_error = None;
                        state.set_entries(entries);
                    }
                    Err(err) => {
                        state.last_error = Some(err);
                    }
                }
            }
            UiMessage::DrivesLoaded(drives) => {
                self.drives = drives;
            }
            UiMessage::FolderSizeReady { pane, path, size } => {
                self.model.pane_mut(pane).folder_sizes.insert(path, size);
            }
            UiMessage::Transfer(ev) => match ev {
                TransferEvent::Progress(prog) => {
                    let ctrl = self
                        .active_transfer
                        .as_ref()
                        .map(|(_, c)| c.clone())
                        .unwrap_or_default();
                    self.active_transfer = Some((prog, ctrl));
                }
                TransferEvent::Conflict { info, respond } => {
                    self.modal = ActiveModal::Conflict {
                        info,
                        respond,
                        apply_to_all: false,
                    };
                }
                TransferEvent::Finished(prog) => {
                    self.status_note = match prog.status {
                        TransferStatus::Completed => format!("Done ({} files)", prog.files_done),
                        TransferStatus::Cancelled => "Cancelled".into(),
                        TransferStatus::Failed => {
                            prog.error.clone().unwrap_or_else(|| "Failed".into())
                        }
                        _ => String::new(),
                    };
                    self.active_transfer = None;
                    self.reload_pane(PaneId::Left);
                    self.reload_pane(PaneId::Right);
                }
            },
            UiMessage::SearchEngineInfo { used_everything } => {
                if let ActiveModal::Search {
                    used_everything: flag,
                    ..
                } = &mut self.modal
                {
                    *flag = Some(used_everything);
                }
            }
            UiMessage::Search(ev) => {
                if let ActiveModal::Search {
                    hits,
                    searching,
                    scanned,
                    matched,
                    error,
                    ..
                } = &mut self.modal
                {
                    match ev {
                        SearchEvent::Hit(h) => {
                            hits.push(h);
                            *matched = hits.len();
                        }
                        SearchEvent::Done {
                            scanned: sc,
                            matched: mc,
                        } => {
                            *searching = false;
                            *scanned = sc;
                            *matched = mc;
                            self.status_note = format!("Search done: {mc} / {sc}");
                        }
                        SearchEvent::Error(e) => {
                            *searching = false;
                            *error = Some(e.clone());
                            self.status_note = e;
                        }
                    }
                }
            }
            UiMessage::FsChanged(dir) => {
                if self.model.left.current_path().as_local() == Some(dir.as_path()) {
                    self.reload_pane(PaneId::Left);
                }
                if self.model.right.current_path().as_local() == Some(dir.as_path()) {
                    self.reload_pane(PaneId::Right);
                }
            }
            UiMessage::IncomingInstancePaths(paths) => {
                if let Some(first) = paths.first() {
                    self.navigate_pane(self.model.active, VfsPath::Local(first.clone()));
                }
            }
        }
    }

    pub(crate) fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = ActiveModal::None;
        window.focus(&self.focus_handle, cx);
    }

    fn any_input_focused(&self, window: &Window, cx: &App) -> bool {
        self.search_root_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
            || self
                .search_name_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .search_content_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .modal_text_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .quick_filter_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .settings_ui_font_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .settings_list_font_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .settings_everything_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .settings_terminal_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn refresh_drives(&self) {
        let tx = self.msg_tx.clone();
        self.rt.spawn_blocking(move || {
            let _ = tx.send(UiMessage::DrivesLoaded(list_drives()));
        });
    }

    pub(crate) fn sync_watched_dirs(&mut self) {
        let mut dirs = Vec::new();
        if let Some(p) = self.model.left.current_path().as_local() {
            dirs.push(p.to_path_buf());
        }
        if let Some(p) = self.model.right.current_path().as_local() {
            if !dirs.iter().any(|d| d == p) {
                dirs.push(p.to_path_buf());
            }
        }
        if let Some(w) = &mut self._watcher {
            w.set_watched_dirs(dirs);
        }
    }

    pub(crate) fn reload_pane(&mut self, pane: PaneId) {
        let state = self.model.pane_mut(pane);
        state.is_loading = true;
        let expected_path = state.current_path().clone();
        let include_hidden = state.show_hidden;
        let tx = self.msg_tx.clone();
        let vfs = self.virtual_lists.clone();

        self.rt.spawn(async move {
            let opts = ReadDirOptions { include_hidden };
            let res = match &expected_path {
                VfsPath::Local(_) => LocalFs::new().read_dir(&expected_path, opts).await,
                VfsPath::VirtualList { .. } => vfs.read_dir(&expected_path, opts).await,
            };
            let _ = tx.send(UiMessage::DirLoaded {
                pane,
                expected_path,
                result: res.map_err(|e| e.to_string()),
            });
        });
    }

    pub(crate) fn navigate_pane(&mut self, pane: PaneId, target: VfsPath) {
        self.model.active = pane;
        let state = self.model.pane_mut(pane);
        state.tabs.navigate(target);
        state.quick_filter.clear();
        state.selected_paths.clear();
        self.reload_pane(pane);
        self.sync_watched_dirs();
        self.persist_state();
    }

    pub(crate) fn navigate_up(&mut self, pane: PaneId) {
        self.model.active = pane;
        if self
            .model
            .pane_mut(pane)
            .navigate_up_with_restore()
            .is_some()
        {
            self.reload_pane(pane);
            self.sync_watched_dirs();
            self.persist_state();
        }
    }

    fn go_back(&mut self, pane: PaneId) {
        if self.model.pane_mut(pane).tabs.go_back().is_some() {
            self.reload_pane(pane);
            self.sync_watched_dirs();
        }
    }

    fn go_forward(&mut self, pane: PaneId) {
        if self.model.pane_mut(pane).tabs.go_forward().is_some() {
            self.reload_pane(pane);
            self.sync_watched_dirs();
        }
    }

    pub(crate) fn persist_state(&self) {
        if !self.persist_enabled {
            return;
        }
        let _ = atomic_write_toml(&self.paths.config_file(), &self.config);
        let tabs = PersistedTabs {
            left_active: self.model.left.tabs.active_index(),
            right_active: self.model.right.tabs.active_index(),
            left: self.model.left.tabs.tabs().to_vec(),
            right: self.model.right.tabs.tabs().to_vec(),
        };
        let _ = atomic_write_toml(&self.paths.tabs_file(), &tabs);
        let _ = atomic_write_toml(&self.paths.hotlist_file(), &self.hotlist);
    }

    pub(crate) fn start_transfer(
        &mut self,
        kind: TransferKind,
        sources: Vec<PathBuf>,
        dst_dir: PathBuf,
    ) {
        if sources.is_empty() {
            return;
        }
        let job_id = self.next_job_id;
        self.next_job_id += 1;
        let ctrl = TransferControl::new();
        let rx = TransferEngine::spawn_job(
            TransferJob {
                id: job_id,
                kind,
                sources,
                destination_dir: dst_dir,
            },
            ctrl.clone(),
        );
        self.active_transfer = Some((
            TransferProgress {
                job_id,
                kind,
                status: TransferStatus::Pending,
                current_file: None,
                bytes_done: 0,
                bytes_total: 0,
                files_done: 0,
                files_total: 0,
                bytes_per_sec: 0,
                error: None,
            },
            ctrl,
        ));
        let tx = self.msg_tx.clone();
        std::thread::spawn(move || {
            while let Ok(ev) = rx.recv() {
                if tx.send(UiMessage::Transfer(ev)).is_err() {
                    break;
                }
            }
        });
    }

    fn handle_drop(
        &mut self,
        payload: &FileDragPayload,
        target_pane: PaneId,
        target_dir: PathBuf,
        target_kind: DropTargetKind,
    ) {
        let button = if payload.button == MouseButton::Right {
            DragButton::Right
        } else {
            DragButton::Left
        };
        let mods = DragModifiers {
            shift: self.active_modifiers.shift,
            ctrl: self.active_modifiers.control,
        };
        match resolve_drop_intent(
            payload.source_pane,
            target_pane,
            target_dir,
            &target_kind,
            button,
            mods,
        ) {
            DropIntent::Copy(dst) => {
                self.start_transfer(TransferKind::Copy, payload.paths.clone(), dst)
            }
            DropIntent::Move(dst) => {
                self.start_transfer(TransferKind::Move, payload.paths.clone(), dst)
            }
            DropIntent::ContextMenu(dst) => {
                self.modal = ActiveModal::RightDragMenu {
                    sources: payload.paths.clone(),
                    target_dir: dst,
                };
            }
            DropIntent::Ignored => {}
        }
    }

    pub(crate) fn copy_or_cut_clipboard(&mut self, op: ClipboardOp) {
        let paths = self.model.active_pane().effective_selection();
        if paths.is_empty() {
            return;
        }
        match write_file_clipboard(&ClipboardFiles { op, paths }) {
            Ok(()) => self.status_note = "Clipboard updated".into(),
            Err(e) => self.status_note = e.to_string(),
        }
    }

    pub(crate) fn paste_clipboard(&mut self) {
        let Some(dst_dir) = self
            .model
            .active_pane()
            .current_path()
            .as_local()
            .map(PathBuf::from)
        else {
            return;
        };
        let Ok(Some(files)) = read_file_clipboard() else {
            return;
        };
        if files.op == ClipboardOp::Copy && files.paths.len() == 1 {
            let src = &files.paths[0];
            if src.parent() == Some(dst_dir.as_path()) && src.is_file() {
                let name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let copy_name = generate_copy_name(&dst_dir, &name, false, self.config.locale);
                let _ = std::fs::copy(src, dst_dir.join(copy_name));
                self.reload_pane(self.model.active);
                return;
            }
        }
        let kind = match files.op {
            ClipboardOp::Copy => TransferKind::Copy,
            ClipboardOp::Cut => TransferKind::Move,
        };
        self.start_transfer(kind, files.paths, dst_dir);
    }

    pub(crate) fn delete_selected(&mut self, permanent: bool) {
        let paths = self.model.active_pane().effective_selection();
        if paths.is_empty() {
            return;
        }
        let pane = self.model.active;
        if permanent {
            for p in paths {
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(&p);
                } else {
                    let _ = std::fs::remove_file(&p);
                }
            }
            self.reload_pane(pane);
        } else {
            match trash_paths(&paths) {
                Ok(()) => self.reload_pane(pane),
                Err(e) => self.status_note = e.to_string(),
            }
        }
    }

    pub(crate) fn open_rename_modal(
        &mut self,
        pane: PaneId,
        entry: &FileEntry,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let name = entry.name.clone();
        let range = rename_stem_range(&name, entry.is_dir());
        self.modal_text_input.update(cx, |s, cx| {
            s.set_value(name, window, cx);
            s.set_selected_range(range.start..range.end, cx);
            s.focus(window, cx);
        });
        self.modal = ActiveModal::Rename {
            pane,
            target_path: entry.path.clone(),
            is_dir: entry.is_dir(),
            stem_selected: true,
        };
    }

    pub(crate) fn open_new_item_modal(
        &mut self,
        pane: PaneId,
        is_dir: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.modal_text_input.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.modal = ActiveModal::NewItem { pane, is_dir };
    }

    pub(crate) fn open_address_bar(
        &mut self,
        pane: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = self.model.pane(pane).current_path().display_path();
        self.modal_text_input.update(cx, |s, cx| {
            s.set_value(text, window, cx);
            s.select_all(window, cx);
            s.focus(window, cx);
        });
        self.modal = ActiveModal::AddressBar { pane };
    }

    pub(crate) fn open_tab_alias_modal(
        &mut self,
        pane: PaneId,
        tab_index: usize,
        alias: String,
        color: TabColor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.modal_text_input.update(cx, |s, cx| {
            s.set_value(alias, window, cx);
            s.select_all(window, cx);
            s.focus(window, cx);
        });
        self.modal = ActiveModal::TabAlias {
            pane,
            tab_index,
            color,
        };
    }

    pub(crate) fn open_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ui_f = self.config.ui_font_family.clone();
        let list_f = self.config.list_font_family.clone();
        let ev_inst = self.config.everything_instance.clone().unwrap_or_default();
        let term = self.config.custom_terminal.clone().unwrap_or_default();
        self.settings_ui_font_input
            .update(cx, |s, cx| s.set_value(ui_f, window, cx));
        self.settings_list_font_input
            .update(cx, |s, cx| s.set_value(list_f, window, cx));
        self.settings_everything_input
            .update(cx, |s, cx| s.set_value(ev_inst, window, cx));
        self.settings_terminal_input
            .update(cx, |s, cx| s.set_value(term, window, cx));
        self.modal = ActiveModal::Settings { active_tab: 0 };
    }

    pub(crate) fn open_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let root_str = self
            .model
            .active_pane()
            .current_path()
            .as_local()
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.search_root_input
            .update(cx, |s, cx| s.set_value(root_str, window, cx));
        self.search_name_input
            .update(cx, |s, cx| s.focus(window, cx));
        self.modal = ActiveModal::Search {
            hits: Vec::new(),
            searching: false,
            scanned: 0,
            matched: 0,
            case_sensitive: false,
            use_regex: false,
            include_subdirs: true,
            used_everything: None,
            error: None,
        };
    }

    pub(crate) fn start_search_from_inputs(&mut self, cx: &mut Context<Self>) {
        let root_raw = self.search_root_input.read(cx).value().trim().to_string();
        let name_query = self.search_name_input.read(cx).value().to_string();
        let content_query = self.search_content_input.read(cx).value().to_string();
        let (case_sensitive, use_regex, include_subdirs) = match &self.modal {
            ActiveModal::Search {
                case_sensitive,
                use_regex,
                include_subdirs,
                ..
            } => (*case_sensitive, *use_regex, *include_subdirs),
            _ => (false, false, true),
        };
        if let Some(prev) = self.search_cancel.take() {
            prev.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());

        let root = if root_raw.is_empty() {
            self.model
                .active_pane()
                .current_path()
                .as_local()
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/"))
        } else {
            PathBuf::from(root_raw)
        };

        let everything_instance = self.config.everything_instance.clone();
        let tx = self.msg_tx.clone();
        let q = SearchQuery {
            root,
            name_pattern: name_query.clone(),
            content_pattern: if content_query.trim().is_empty() {
                None
            } else {
                Some(content_query)
            },
            use_regex,
            case_sensitive,
            include_subdirs,
            max_results: 3_000,
        };

        self.modal = ActiveModal::Search {
            hits: Vec::new(),
            searching: true,
            scanned: 0,
            matched: 0,
            case_sensitive,
            use_regex,
            include_subdirs,
            used_everything: None,
            error: None,
        };

        std::thread::spawn(move || {
            let can_use_everything = q.content_pattern.is_none()
                && !q.use_regex
                && !name_query.trim().is_empty()
                && !name_query.contains('*')
                && !name_query.contains('?');
            if can_use_everything {
                if let Some(found) = EverythingClient::probe_and_search(
                    &name_query,
                    everything_instance.as_deref(),
                    3_000,
                ) {
                    let _ = tx.send(UiMessage::SearchEngineInfo {
                        used_everything: true,
                    });
                    let count = found.len();
                    for p in found {
                        if cancel.load(Ordering::Relaxed) {
                            break;
                        }
                        if let Ok(entry) = LocalFs::stat_sync(&p) {
                            let _ = tx.send(UiMessage::Search(SearchEvent::Hit(SearchHit {
                                entry,
                                matched_line: None,
                                matched_preview: None,
                            })));
                        }
                    }
                    let _ = tx.send(UiMessage::Search(SearchEvent::Done {
                        scanned: count,
                        matched: count,
                    }));
                    return;
                }
            }
            let _ = tx.send(UiMessage::SearchEngineInfo {
                used_everything: false,
            });
            let rx = BuiltinSearchEngine::spawn(q, cancel);
            while let Ok(ev) = rx.recv() {
                if tx.send(UiMessage::Search(ev)).is_err() {
                    break;
                }
            }
        });
    }

    pub(crate) fn stop_search(&mut self) {
        if let Some(cancel) = self.search_cancel.take() {
            cancel.store(true, Ordering::Relaxed);
        }
        if let ActiveModal::Search { searching, .. } = &mut self.modal {
            *searching = false;
        }
    }

    pub(crate) fn feed_search_to_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let ActiveModal::Search { hits, .. } = &self.modal {
            let query = self.search_name_input.read(cx).value().to_string();
            let id = format!("search-{}", uuid::Uuid::new_v4());
            let title = if query.is_empty() {
                "Results".into()
            } else {
                format!("Search: {query}")
            };
            let entries = hits_to_virtual_entries(hits.clone());
            self.virtual_lists.insert(&id, entries);
            self.close_modal(window, cx);
            self.navigate_pane(self.model.active, VfsPath::VirtualList { id, title });
        }
    }

    pub(crate) fn submit_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.modal_text_input.read(cx).value().trim().to_string();
        let modal = std::mem::replace(&mut self.modal, ActiveModal::None);
        match modal {
            ActiveModal::Rename {
                pane, target_path, ..
            } => {
                if !value.is_empty() {
                    if let Some(parent) = target_path.parent() {
                        match std::fs::rename(&target_path, parent.join(&value)) {
                            Ok(()) => {
                                self.model.pane_mut(pane).pending_cursor_name = Some(value);
                                self.reload_pane(pane);
                            }
                            Err(e) => self.status_note = e.to_string(),
                        }
                    }
                }
                window.focus(&self.focus_handle, cx);
            }
            ActiveModal::NewItem { pane, is_dir } => {
                if !value.is_empty() {
                    if let Some(base) = self.model.pane(pane).current_path().as_local() {
                        let target = base.join(&value);
                        let res = if is_dir {
                            std::fs::create_dir(&target)
                        } else {
                            std::fs::OpenOptions::new()
                                .write(true)
                                .create_new(true)
                                .open(&target)
                                .map(|_| ())
                        };
                        match res {
                            Ok(()) => {
                                self.model.pane_mut(pane).pending_cursor_name = Some(value);
                                self.reload_pane(pane);
                            }
                            Err(e) => self.status_note = e.to_string(),
                        }
                    }
                }
                window.focus(&self.focus_handle, cx);
            }
            ActiveModal::AddressBar { pane } => {
                if !value.is_empty() {
                    let p = PathBuf::from(&value);
                    if p.exists() {
                        self.navigate_pane(pane, VfsPath::Local(p));
                    } else {
                        self.status_note = format!("Path not found: {value}");
                    }
                }
                window.focus(&self.focus_handle, cx);
            }
            ActiveModal::TabAlias {
                pane,
                tab_index,
                color,
            } => {
                if let Some(tab_id) = self
                    .model
                    .pane(pane)
                    .tabs
                    .tabs()
                    .get(tab_index)
                    .map(|t| t.id)
                {
                    if let Some(tab) = self.model.pane_mut(pane).tabs.tab_by_id_mut(tab_id) {
                        tab.alias = if value.is_empty() { None } else { Some(value) };
                        tab.color = color;
                    }
                    self.persist_state();
                }
                window.focus(&self.focus_handle, cx);
            }
            other => {
                self.modal = other;
            }
        }
    }

    fn open_cursor_entry(&mut self, pane: PaneId) {
        if let Some(entry) = self.model.pane(pane).cursor_entry().cloned() {
            if entry.is_dir() {
                self.navigate_pane(pane, VfsPath::Local(entry.path));
            } else {
                let _ = open_default(&entry.path);
            }
        }
    }

    fn measure_folder(&self, pane: PaneId, path: PathBuf) {
        let tx = self.msg_tx.clone();
        self.rt.spawn(async move {
            let size = calculate_folder_size(path.clone(), Arc::new(AtomicBool::new(false))).await;
            let _ = tx.send(UiMessage::FolderSizeReady { pane, path, size });
        });
    }

    fn handle_empty_space_mouse_down(
        &mut self,
        pane: PaneId,
        pos: Point<Pixels>,
        click_count: usize,
    ) {
        if self.item_click_consumed_pos.take() == Some(pos) {
            return;
        }
        self.model.active = pane;
        let now = Instant::now();
        let is_double = click_count >= 2
            || self
                .last_empty_click
                .is_some_and(|(prev_pane, prev_time, prev_pos)| {
                    prev_pane == pane
                        && now.duration_since(prev_time) <= Duration::from_millis(450)
                        && (f32::from(pos.x) - f32::from(prev_pos.x)).abs() <= 8.0
                        && (f32::from(pos.y) - f32::from(prev_pos.y)).abs() <= 8.0
                });
        if is_double {
            self.last_empty_click = None;
            self.navigate_up(pane);
        } else {
            self.last_empty_click = Some((pane, now, pos));
        }
    }

    fn sort_by(&mut self, pane: PaneId, field: SortField) {
        let mut spec = self.model.pane(pane).sort_spec;
        spec.direction = if spec.field == field && spec.direction == SortDirection::Asc {
            SortDirection::Desc
        } else {
            SortDirection::Asc
        };
        spec.field = field;
        self.model.pane_mut(pane).resort(spec);
    }

    fn render_sidebar(&self, pal: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let locale = self.config.locale;
        let ui_fs = self.config.ui_font_size;
        let drives = self.drives.clone();
        let hotlist = self.hotlist.items.clone();

        div()
            .flex()
            .flex_col()
            .w(px(184.0))
            .h_full()
            .p(px(6.0))
            .gap(px(3.0))
            .bg(pal.bg_header)
            .border_r_1()
            .border_color(pal.border)
            .overflow_hidden()
            .child(
                div()
                    .text_size(px(ui_fs - 1.0))
                    .text_color(pal.text_muted)
                    .px(px(4.0))
                    .child(t(locale, TextKey::DrivesSection)),
            )
            .children(drives.into_iter().enumerate().map(|(i, d)| {
                let p = d.path.clone();
                div()
                    .id(SharedString::from(format!("sb-drv-{i}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(3.0))
                    .hover(|s| s.bg(pal.bg_row_hover))
                    .cursor_pointer()
                    .text_size(px(ui_fs))
                    .text_color(pal.text_primary)
                    .child(
                        Icon::new(IconName::HardDrive)
                            .size(px(ui_fs))
                            .text_color(pal.text_secondary),
                    )
                    .child(SharedString::from(d.label))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _w, cx| {
                            this.navigate_pane(this.model.active, VfsPath::Local(p.clone()));
                            cx.notify();
                        }),
                    )
            }))
            .child(
                div()
                    .mt(px(8.0))
                    .text_size(px(ui_fs - 1.0))
                    .text_color(pal.text_muted)
                    .px(px(4.0))
                    .child(t(locale, TextKey::HotlistSection)),
            )
            .children(hotlist.into_iter().enumerate().map(|(i, item)| {
                let p = item.path.clone();
                div()
                    .id(SharedString::from(format!("sb-hl-{i}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(3.0))
                    .hover(|s| s.bg(pal.bg_row_hover))
                    .cursor_pointer()
                    .text_size(px(ui_fs))
                    .text_color(pal.text_primary)
                    .child(
                        Icon::new(IconName::Folder)
                            .size(px(ui_fs))
                            .text_color(pal.folder_icon),
                    )
                    .child(SharedString::from(item.title))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _w, cx| {
                            this.navigate_pane(this.model.active, VfsPath::Local(p.clone()));
                            cx.notify();
                        }),
                    )
            }))
    }

    fn render_pane(
        &mut self,
        pane: PaneId,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_active = self.model.active == pane;
        let locale = self.config.locale;
        let hit_mode = self.config.hit_test_mode;
        let ext_mode = self.config.ext_column_mode;
        let row_h = self.config.row_height;
        let ui_fs = self.config.ui_font_size;
        let list_fs = self.config.list_font_size;
        let list_font = SharedString::from(self.config.list_font_family.clone());
        let icon_sz = (list_fs + 2.0).min(row_h - 4.0).max(12.0);

        let state = self.model.pane(pane);
        let tabs_snapshot = state.tabs.tabs().to_vec();
        let active_tab_idx = state.tabs.active_index();
        let cur_vfs = state.current_path().clone();
        let bread_segs = breadcrumb_segments(&cur_vfs);
        let visible_entries: Vec<FileEntry> = state.visible_entries().cloned().collect();
        let cursor_idx = state.cursor_index;
        let selected = state.selected_paths.clone();
        let folder_sizes = state.folder_sizes.clone();
        let filter_text = state.quick_filter.clone();
        let error_text = state.last_error.clone();
        let loading = state.is_loading;

        // Tab bar
        let mut tab_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(px((ui_fs + 16.0).max(28.0)))
            .bg(pal.bg_tab_inactive)
            .border_b_1()
            .border_color(pal.border)
            .overflow_hidden();

        for (idx, tab) in tabs_snapshot.iter().enumerate() {
            let is_cur = idx == active_tab_idx;
            let tab_id = tab.id;
            let drop_dir = tab.current_path.as_local().map(PathBuf::from);
            let title = tab.display_title();
            let lock_mode = tab.lock_mode;
            let dot_color = tab_color_hsla(tab.color);

            let mut item = div()
                .id(SharedString::from(format!("tab-{pane:?}-{}", tab_id.0)))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(4.0))
                .px(px(8.0))
                .h_full()
                .bg(if is_cur {
                    pal.bg_tab_active
                } else {
                    pal.bg_tab_inactive
                })
                .border_r_1()
                .border_color(pal.border)
                .text_size(px(ui_fs))
                .text_color(if is_cur {
                    pal.text_primary
                } else {
                    pal.text_secondary
                })
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _w, cx| {
                        this.model.active = pane;
                        if this.model.pane_mut(pane).tabs.click_tab_header(idx) {
                            this.reload_pane(pane);
                            this.sync_watched_dirs();
                        }
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _ev, _w, cx| {
                        if let TabCloseResult::Closed(_) =
                            this.model.pane_mut(pane).tabs.close_tab(idx)
                        {
                            this.reload_pane(pane);
                            this.persist_state();
                        }
                        cx.notify();
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, _w, cx| {
                        this.modal = ActiveModal::ContextMenu {
                            pane,
                            target: None,
                            tab_index: Some(idx),
                            position: ev.position,
                        };
                        cx.notify();
                    }),
                )
                .on_drop(cx.listener(move |this, payload: &FileDragPayload, _w, cx| {
                    if let Some(dir) = drop_dir.clone() {
                        this.handle_drop(payload, pane, dir, DropTargetKind::TabHeader(tab_id));
                        cx.notify();
                    }
                }));

            if let Some(c) = dot_color {
                item = item.child(div().w(px(6.0)).h(px(6.0)).rounded_full().bg(c));
            }
            if lock_mode.is_locked() {
                let lock_color = if lock_mode == TabLockMode::Locked {
                    pal.warning
                } else {
                    pal.accent
                };
                item = item.child(
                    Icon::new(IconName::Lock)
                        .size(px((ui_fs - 1.0).max(10.0)))
                        .text_color(lock_color),
                );
                if lock_mode == TabLockMode::LockedAllowDirChange {
                    item = item.child(
                        div()
                            .text_size(px(ui_fs - 2.0))
                            .text_color(pal.accent)
                            .child("*"),
                    );
                }
            } else {
                let _ = tab_lock_badge(lock_mode);
            }
            item = item.child(SharedString::from(title));
            tab_bar = tab_bar.child(item);
        }

        tab_bar = tab_bar.child(
            div()
                .id(SharedString::from(format!("new-tab-{pane:?}")))
                .px(px(8.0))
                .h_full()
                .flex()
                .items_center()
                .text_color(pal.text_secondary)
                .cursor_pointer()
                .child("+")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, _w, cx| {
                        let cur = this.model.pane(pane).current_path().clone();
                        this.model.pane_mut(pane).tabs.open_tab(cur, true);
                        this.persist_state();
                        cx.notify();
                    }),
                ),
        );

        // Breadcrumb bar
        let mut bread = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .w_full()
            .h(px((ui_fs + 14.0).max(26.0)))
            .px(px(6.0))
            .bg(if is_active {
                pal.bg_header_active
            } else {
                pal.bg_header
            })
            .border_b_1()
            .border_color(pal.border)
            .overflow_hidden();

        for (i, (label, seg_path)) in bread_segs.into_iter().enumerate() {
            let nav_path = seg_path.clone();
            let drop_path = seg_path.clone();
            if i > 0 {
                bread = bread.child(
                    div()
                        .text_size(px(ui_fs - 1.0))
                        .text_color(pal.text_muted)
                        .child(">"),
                );
            }
            bread = bread.child(
                div()
                    .id(SharedString::from(format!("bc-{pane:?}-{i}")))
                    .px(px(4.0))
                    .rounded(px(3.0))
                    .text_size(px(ui_fs))
                    .text_color(pal.text_primary)
                    .hover(|s| s.bg(pal.bg_button_hover))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _w, cx| {
                            if !nav_path.as_os_str().is_empty() {
                                this.navigate_pane(pane, VfsPath::Local(nav_path.clone()));
                                cx.notify();
                            }
                        }),
                    )
                    .on_drop(cx.listener(move |this, payload: &FileDragPayload, _w, cx| {
                        if !drop_path.as_os_str().is_empty() {
                            this.handle_drop(
                                payload,
                                pane,
                                drop_path.clone(),
                                DropTargetKind::Breadcrumb(drop_path.clone()),
                            );
                            cx.notify();
                        }
                    }))
                    .child(SharedString::from(label)),
            );
        }

        bread = bread.child(
            div()
                .id(SharedString::from(format!("bc-edit-{pane:?}")))
                .flex_1()
                .h_full()
                .cursor_text()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _ev, window, cx| {
                        this.open_address_bar(pane, window, cx);
                        cx.notify();
                    }),
                ),
        );

        // Sortable column headers
        let header = div()
            .flex()
            .flex_row()
            .items_center()
            .w_full()
            .h(px((list_fs + 11.0).max(24.0)))
            .px(px(8.0))
            .font_family(list_font.clone())
            .bg(pal.bg_header)
            .border_b_1()
            .border_color(pal.border)
            .text_size(px((list_fs - 1.5).max(10.0)))
            .text_color(pal.text_secondary)
            .child(
                div()
                    .id(SharedString::from(format!("hdr-name-{pane:?}")))
                    .flex_1()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _w, cx| {
                            this.sort_by(pane, SortField::Name);
                            cx.notify();
                        }),
                    )
                    .child(t(locale, TextKey::ColName)),
            )
            .when(ext_mode == ExtensionColumnMode::Separate, |d| {
                d.child(
                    div()
                        .id(SharedString::from(format!("hdr-ext-{pane:?}")))
                        .w(px(64.0))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _ev, _w, cx| {
                                this.sort_by(pane, SortField::Extension);
                                cx.notify();
                            }),
                        )
                        .child(t(locale, TextKey::ColExt)),
                )
            })
            .child(
                div()
                    .id(SharedString::from(format!("hdr-size-{pane:?}")))
                    .w(px(86.0))
                    .text_right()
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _w, cx| {
                            this.sort_by(pane, SortField::Size);
                            cx.notify();
                        }),
                    )
                    .child(t(locale, TextKey::ColSize)),
            )
            .child(
                div()
                    .id(SharedString::from(format!("hdr-mod-{pane:?}")))
                    .w(px(126.0))
                    .pl(px(8.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _w, cx| {
                            this.sort_by(pane, SortField::Modified);
                            cx.notify();
                        }),
                    )
                    .child(t(locale, TextKey::ColModified)),
            );

        // Virtualized file list (+1 row for `..`)
        let row_count = visible_entries.len() + 1;
        let list_entries = visible_entries;
        let list_sizes = folder_sizes;
        let pane_drop_dir = cur_vfs.as_local().map(PathBuf::from);
        let entity = cx.entity().clone();
        let row_font = list_font;

        let list = uniform_list(
            SharedString::from(format!("list-{pane:?}")),
            row_count,
            move |range, _window, _cx| {
                let mut rows = Vec::with_capacity(range.len());
                for r in range {
                    let bg = if r % 2 == 1 {
                        pal.bg_row_alt
                    } else {
                        pal.bg_panel
                    };
                    if r == 0 {
                        let ent = entity.clone();
                        rows.push(
                            div()
                                .id(SharedString::from(format!("row-up-{pane:?}")))
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap(px(6.0))
                                .w_full()
                                .h(px(row_h))
                                .px(px(8.0))
                                .font_family(row_font.clone())
                                .bg(bg)
                                .text_size(px(list_fs))
                                .text_color(pal.text_secondary)
                                .hover(|s| s.bg(pal.bg_row_hover))
                                .on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
                                    ent.update(cx, |this, cx| {
                                        this.item_click_consumed_pos = Some(ev.position);
                                        this.model.active = pane;
                                        let now = Instant::now();
                                        let up_marker = PathBuf::from("..");
                                        let is_double = ev.click_count >= 2
                                            || this.last_item_click.as_ref().is_some_and(
                                                |(p, path, t)| {
                                                    *p == pane
                                                        && *path == up_marker
                                                        && now.duration_since(*t)
                                                            <= Duration::from_millis(450)
                                                },
                                            );
                                        if is_double {
                                            this.last_item_click = None;
                                            this.navigate_up(pane);
                                        } else {
                                            this.last_item_click = Some((pane, up_marker, now));
                                        }
                                        cx.notify();
                                    });
                                })
                                .child(
                                    Icon::new(IconName::ArrowUp)
                                        .size(px(icon_sz - 1.0))
                                        .text_color(pal.text_muted),
                                )
                                .child("..")
                                .into_any_element(),
                        );
                        continue;
                    }
                    let idx = r - 1;
                    let entry = &list_entries[idx];
                    let is_sel = selected.contains(&entry.path);
                    let is_cur = is_active && idx == cursor_idx;
                    let row_bg = if is_sel {
                        pal.bg_row_selected
                    } else if is_cur {
                        pal.bg_row_hover
                    } else {
                        bg
                    };
                    let icon_name = entry_icon_name(entry);
                    let icon_color = if entry.is_dir() {
                        pal.folder_icon
                    } else {
                        pal.file_icon
                    };
                    let display_name =
                        if ext_mode == ExtensionColumnMode::Separate && !entry.is_dir() {
                            entry.stem.clone()
                        } else {
                            entry.name.clone()
                        };
                    let size_str = if entry.is_dir() {
                        list_sizes
                            .get(&entry.path)
                            .map(|&s| format_size(s))
                            .unwrap_or_else(|| "<DIR>".into())
                    } else {
                        format_size(entry.size)
                    };
                    let mod_str = format_modified(entry.modified);

                    let path_click = entry.path.clone();
                    let path_drag = entry.path.clone();
                    let path_drop = entry.path.clone();
                    let path_ctx = entry.path.clone();
                    let is_dir = entry.is_dir();
                    let ent_click = entity.clone();
                    let ent_drop = entity.clone();
                    let ent_ctx = entity.clone();
                    let ent_row_click = entity.clone();
                    let path_row_click = entry.path.clone();
                    let drag_payload = FileDragPayload {
                        source_pane: pane,
                        paths: if selected.contains(&path_drag) {
                            selected.iter().cloned().collect()
                        } else {
                            vec![path_drag]
                        },
                        button: MouseButton::Left,
                    };

                    let name_zone = div()
                        .id(SharedString::from(format!("nm-{pane:?}-{idx}")))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap(px(6.0))
                        .cursor_pointer()
                        .on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
                            let path_c = path_click.clone();
                            ent_click.update(cx, |this, cx| {
                                this.item_click_consumed_pos = Some(ev.position);
                                this.model.active = pane;
                                let pstate = this.model.pane_mut(pane);
                                pstate.cursor_index = idx;
                                let now = Instant::now();
                                let is_double = ev.click_count >= 2
                                    || this.last_item_click.as_ref().is_some_and(
                                        |(p, prev_path, t)| {
                                            *p == pane
                                                && *prev_path == path_c
                                                && now.duration_since(*t)
                                                    <= Duration::from_millis(450)
                                        },
                                    );
                                let pstate = this.model.pane_mut(pane);
                                if ev.modifiers.control {
                                    if !pstate.selected_paths.remove(&path_c) {
                                        pstate.selected_paths.insert(path_c.clone());
                                    }
                                } else if !is_double {
                                    pstate.selected_paths.clear();
                                    pstate.selected_paths.insert(path_c.clone());
                                }
                                if is_double {
                                    this.last_item_click = None;
                                    if is_dir {
                                        this.navigate_pane(pane, VfsPath::Local(path_c));
                                    } else {
                                        let _ = open_default(&path_c);
                                    }
                                } else {
                                    this.last_item_click = Some((pane, path_c, now));
                                }
                                cx.notify();
                            });
                        })
                        .on_drag(drag_payload, |payload, _pos, _w, cx| {
                            cx.new(|_| payload.clone())
                        })
                        .child(
                            Icon::new(icon_name)
                                .size(px(icon_sz))
                                .text_color(icon_color),
                        )
                        .child(
                            div()
                                .text_size(px(list_fs))
                                .text_color(pal.text_primary)
                                .child(SharedString::from(display_name)),
                        );

                    let trailing_zone = div()
                        .id(SharedString::from(format!("tr-{pane:?}-{idx}")))
                        .flex_1()
                        .h_full();

                    rows.push(
                        div()
                            .id(SharedString::from(format!("row-{pane:?}-{idx}")))
                            .flex()
                            .flex_row()
                            .items_center()
                            .w_full()
                            .h(px(row_h))
                            .px(px(8.0))
                            .font_family(row_font.clone())
                            .bg(row_bg)
                            .hover(|s| s.bg(pal.bg_row_hover))
                            .when(hit_mode == HitTestMode::FullRow, |d| {
                                d.on_mouse_down(MouseButton::Left, move |ev, _w, cx| {
                                    let p = path_row_click.clone();
                                    ent_row_click.update(cx, |this, cx| {
                                        if this.item_click_consumed_pos == Some(ev.position) {
                                            return;
                                        }
                                        this.item_click_consumed_pos = Some(ev.position);
                                        this.model.active = pane;
                                        let now = Instant::now();
                                        let is_double = ev.click_count >= 2
                                            || this.last_item_click.as_ref().is_some_and(
                                                |(prev_pane, prev_path, t)| {
                                                    *prev_pane == pane
                                                        && *prev_path == p
                                                        && now.duration_since(*t)
                                                            <= Duration::from_millis(450)
                                                },
                                            );
                                        let ps = this.model.pane_mut(pane);
                                        ps.cursor_index = idx;
                                        if !is_double {
                                            ps.selected_paths.clear();
                                            ps.selected_paths.insert(p.clone());
                                        }
                                        if is_double {
                                            this.last_item_click = None;
                                            if is_dir {
                                                this.navigate_pane(pane, VfsPath::Local(p));
                                            } else {
                                                let _ = open_default(&p);
                                            }
                                        } else {
                                            this.last_item_click = Some((pane, p, now));
                                        }
                                        cx.notify();
                                    });
                                })
                            })
                            .on_mouse_down(MouseButton::Right, move |ev, _w, cx| {
                                let p = path_ctx.clone();
                                let shift = ev.modifiers.shift;
                                let pos = ev.position;
                                ent_ctx.update(cx, |this, cx| {
                                    this.model.active = pane;
                                    if shift {
                                        #[cfg(windows)]
                                        {
                                            let _ = rc_platform::show_native_context_menu(
                                                0,
                                                &[p.clone()],
                                                0,
                                                0,
                                            );
                                            return;
                                        }
                                    }
                                    this.modal = ActiveModal::ContextMenu {
                                        pane,
                                        target: Some(p),
                                        tab_index: None,
                                        position: pos,
                                    };
                                    cx.notify();
                                });
                            })
                            .when(is_dir, |d| {
                                d.on_drop(move |payload: &FileDragPayload, _w, cx| {
                                    let dst = path_drop.clone();
                                    ent_drop.update(cx, |this, cx| {
                                        this.handle_drop(
                                            payload,
                                            pane,
                                            dst.clone(),
                                            DropTargetKind::Subfolder(dst),
                                        );
                                        cx.notify();
                                    });
                                })
                            })
                            .child(name_zone)
                            .child(trailing_zone)
                            .when(ext_mode == ExtensionColumnMode::Separate, |d| {
                                d.child(
                                    div()
                                        .w(px(64.0))
                                        .text_size(px((list_fs - 1.0).max(10.0)))
                                        .text_color(pal.text_secondary)
                                        .child(SharedString::from(entry.extension.clone())),
                                )
                            })
                            .child(
                                div()
                                    .w(px(86.0))
                                    .text_right()
                                    .text_size(px((list_fs - 1.0).max(10.0)))
                                    .text_color(pal.text_secondary)
                                    .child(SharedString::from(size_str)),
                            )
                            .child(
                                div()
                                    .w(px(126.0))
                                    .pl(px(8.0))
                                    .text_size(px((list_fs - 1.5).max(10.0)))
                                    .text_color(pal.text_muted)
                                    .child(SharedString::from(mod_str)),
                            )
                            .into_any_element(),
                    );
                }
                rows
            },
        )
        .flex_1()
        .w_full();

        let overscroll = div()
            .id(SharedString::from(format!("overscroll-{pane:?}")))
            .w_full()
            .h(px(row_h * 2.5))
            .bg(pal.bg_panel);

        let list_area = div()
            .id(SharedString::from(format!("list-area-{pane:?}")))
            .flex()
            .flex_col()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &gpui::MouseDownEvent, _w, cx| {
                    this.handle_empty_space_mouse_down(pane, ev.position, ev.click_count);
                    cx.notify();
                }),
            )
            .child(list)
            .child(overscroll);

        let show_qf = is_active && self.quick_filter_visible;
        let qf_input = self.quick_filter_input.clone();

        div()
            .flex()
            .flex_col()
            .flex_1()
            .h_full()
            .bg(pal.bg_panel)
            .border_1()
            .border_color(pal.border)
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(move |this, _ev, _w, cx| {
                    this.go_back(pane);
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(move |this, _ev, _w, cx| {
                    this.go_forward(pane);
                    cx.notify();
                }),
            )
            .on_drop(cx.listener(move |this, ext: &ExternalPaths, _w, cx| {
                if let Some(dst) = pane_drop_dir.clone() {
                    this.start_transfer(TransferKind::Copy, ext.paths().to_vec(), dst);
                    cx.notify();
                }
            }))
            .on_drop(cx.listener(move |this, payload: &FileDragPayload, _w, cx| {
                if let Some(dst) = this
                    .model
                    .pane(pane)
                    .current_path()
                    .as_local()
                    .map(PathBuf::from)
                {
                    this.handle_drop(payload, pane, dst, DropTargetKind::EmptyArea);
                    cx.notify();
                }
            }))
            .child(tab_bar)
            .child(bread)
            .child(header)
            .child(list_area)
            .when_some(error_text, |d, err| {
                d.child(
                    div()
                        .px(px(8.0))
                        .py(px(3.0))
                        .bg(pal.danger)
                        .text_size(px(ui_fs - 1.0))
                        .text_color(pal.text_primary)
                        .child(SharedString::from(err)),
                )
            })
            .when(show_qf, |d| {
                d.child(
                    div()
                        .px(px(6.0))
                        .py(px(4.0))
                        .bg(pal.bg_header)
                        .border_t_1()
                        .border_color(pal.border)
                        .child(Input::new(&qf_input).cleanable(true)),
                )
            })
            .when(!show_qf && (!filter_text.is_empty() || loading), |d| {
                let text = if loading {
                    "Loading...".to_string()
                } else {
                    format!("Filter: {filter_text}")
                };
                d.child(
                    div()
                        .px(px(8.0))
                        .py(px(2.0))
                        .bg(pal.bg_header)
                        .text_size(px(ui_fs - 1.0))
                        .text_color(pal.accent)
                        .child(SharedString::from(text)),
                )
            })
    }
}

pub(crate) fn menu_item(
    id: &'static str,
    label: &'static str,
    ui_fs: f32,
    pal: Palette,
    handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(8.0))
        .py(px(5.0))
        .rounded(px(4.0))
        .hover(|s| s.bg(pal.bg_row_hover))
        .cursor_pointer()
        .text_size(px(ui_fs))
        .text_color(pal.text_primary)
        .child(label)
        .on_mouse_down(MouseButton::Left, handler)
}

fn toolbar_btn(
    id: &'static str,
    label: &'static str,
    icon: Option<IconName>,
    active: bool,
    ui_fs: f32,
    pal: Palette,
    handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(4.0))
        .px(px(8.0))
        .py(px(3.0))
        .rounded(px(4.0))
        .bg(if active {
            pal.bg_button_active
        } else {
            pal.bg_button
        })
        .hover(|s| s.bg(pal.bg_button_hover))
        .cursor_pointer()
        .text_size(px((ui_fs - 0.5).max(10.5)))
        .text_color(pal.text_primary)
        .when_some(icon, |d, ic| {
            d.child(
                Icon::new(ic)
                    .size(px((ui_fs + 1.0).max(12.0)))
                    .text_color(pal.text_secondary),
            )
        })
        .child(label)
        .on_mouse_down(MouseButton::Left, handler)
}

impl Render for RustCommanderWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drain_messages();
        let pal = Palette::for_mode(self.config.theme);
        let locale = self.config.locale;
        let ui_fs = self.config.ui_font_size;
        let ui_font = SharedString::from(self.config.ui_font_family.clone());

        let mut drives_row = div().flex().flex_row().items_center().gap(px(4.0));
        for (i, d) in self.drives.clone().into_iter().enumerate() {
            let p = d.path.clone();
            drives_row = drives_row.child(
                div()
                    .id(SharedString::from(format!("drv-{i}")))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(7.0))
                    .py(px(2.0))
                    .rounded(px(4.0))
                    .bg(pal.bg_button)
                    .hover(|s| s.bg(pal.bg_button_hover))
                    .cursor_pointer()
                    .text_size(px((ui_fs - 0.5).max(10.5)))
                    .text_color(pal.text_primary)
                    .child(
                        Icon::new(IconName::HardDrive)
                            .size(px((ui_fs).max(11.0)))
                            .text_color(pal.text_secondary),
                    )
                    .child(SharedString::from(d.label))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _ev, _w, cx| {
                            this.navigate_pane(this.model.active, VfsPath::Local(p.clone()));
                            cx.notify();
                        }),
                    ),
            );
        }

        let show_sidebar = self.config.show_sidebar;
        let show_hidden = self.config.show_hidden;
        let ext_separate = self.config.ext_column_mode == ExtensionColumnMode::Separate;
        let name_only = self.config.hit_test_mode == HitTestMode::NameOnly;

        let menu_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_start()
            .w_full()
            .h(px((ui_fs + 20.0).max(32.0)))
            .px(px(8.0))
            .gap(px(4.0))
            .bg(pal.bg_header)
            .border_b_1()
            .border_color(pal.border)
            .child(toolbar_btn(
                "act-side",
                t(locale, TextKey::BtnSidebar),
                Some(IconName::PanelLeft),
                show_sidebar,
                ui_fs,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.config.show_sidebar = !this.config.show_sidebar;
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-hotlist",
                t(locale, TextKey::BtnHotlist),
                Some(IconName::Star),
                false,
                ui_fs,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.modal = ActiveModal::Hotlist;
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-search",
                t(locale, TextKey::BtnSearch),
                Some(IconName::Search),
                false,
                ui_fs,
                pal,
                cx.listener(|this, _ev, window, cx| {
                    this.open_global_search(window, cx);
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-hidden",
                t(locale, TextKey::BtnToggleHidden),
                None,
                show_hidden,
                ui_fs,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    let v = !this.config.show_hidden;
                    this.config.show_hidden = v;
                    this.model.left.show_hidden = v;
                    this.model.right.show_hidden = v;
                    this.reload_pane(PaneId::Left);
                    this.reload_pane(PaneId::Right);
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-ext",
                t(locale, TextKey::BtnExtMode),
                None,
                ext_separate,
                ui_fs,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.config.ext_column_mode = match this.config.ext_column_mode {
                        ExtensionColumnMode::Separate => ExtensionColumnMode::Combined,
                        ExtensionColumnMode::Combined => ExtensionColumnMode::Separate,
                    };
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-hit",
                t(locale, TextKey::BtnHitMode),
                None,
                name_only,
                ui_fs,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.config.hit_test_mode = match this.config.hit_test_mode {
                        HitTestMode::NameOnly => HitTestMode::FullRow,
                        HitTestMode::FullRow => HitTestMode::NameOnly,
                    };
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-split",
                t(locale, TextKey::BtnSplitLayout),
                Some(IconName::Columns2),
                false,
                ui_fs,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.model.cycle_split();
                    this.config.split_layout = this.model.split;
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-theme",
                t(locale, TextKey::BtnTheme),
                None,
                false,
                ui_fs,
                pal,
                cx.listener(|this, _ev, window, cx| {
                    this.config.theme = match this.config.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Dark,
                    };
                    sync_component_theme(this.config.theme, Some(window), cx);
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-lang",
                t(locale, TextKey::BtnLang),
                None,
                false,
                ui_fs,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.config.locale = match this.config.locale {
                        Locale::ZhCn => Locale::EnUs,
                        Locale::EnUs => Locale::ZhCn,
                    };
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-settings",
                t(locale, TextKey::BtnSettings),
                Some(IconName::Settings),
                matches!(self.modal, ActiveModal::Settings { .. }),
                ui_fs,
                pal,
                cx.listener(|this, _ev, window, cx| {
                    this.open_settings_modal(window, cx);
                    cx.notify();
                }),
            ));

        let drive_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_start()
            .w_full()
            .h(px((ui_fs + 16.0).max(26.0)))
            .px(px(8.0))
            .bg(pal.bg_window)
            .border_b_1()
            .border_color(pal.border)
            .child(drives_row);

        let toolbar = div()
            .flex()
            .flex_col()
            .w_full()
            .child(menu_bar)
            .child(drive_bar);

        let left_el = self.render_pane(PaneId::Left, pal, cx);
        let right_el = self.render_pane(PaneId::Right, pal, cx);
        let panes = match self.model.split {
            SplitLayout::Vertical => div()
                .flex()
                .flex_row()
                .flex_1()
                .h_full()
                .gap(px(4.0))
                .p(px(4.0))
                .child(left_el)
                .child(right_el),
            SplitLayout::Horizontal => div()
                .flex()
                .flex_col()
                .flex_1()
                .h_full()
                .gap(px(4.0))
                .p(px(4.0))
                .child(left_el)
                .child(right_el),
            SplitLayout::Single => div().flex().flex_row().flex_1().h_full().p(px(4.0)).child(
                if self.model.active == PaneId::Left {
                    left_el
                } else {
                    right_el
                },
            ),
        };

        let body = div()
            .flex()
            .flex_row()
            .flex_1()
            .w_full()
            .overflow_hidden()
            .when(self.config.show_sidebar, |d| {
                d.child(self.render_sidebar(pal, cx))
            })
            .child(panes);

        let status_left = format!(
            "{} items | {}",
            self.model.active_pane().visible_len(),
            self.status_note
        );
        let mut status_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .w_full()
            .h(px((ui_fs + 14.0).max(26.0)))
            .px(px(10.0))
            .bg(pal.bg_header)
            .border_t_1()
            .border_color(pal.border)
            .text_size(px((ui_fs - 1.0).max(10.5)))
            .text_color(pal.text_secondary)
            .child(SharedString::from(status_left));

        if let Some((prog, ctrl)) = self.active_transfer.clone() {
            let pct = if prog.bytes_total > 0 {
                (prog.bytes_done as f64 / prog.bytes_total as f64 * 100.0) as u32
            } else {
                0
            };
            let is_paused = ctrl.is_paused();
            let ctrl_toggle = ctrl.clone();
            let ctrl_cancel = ctrl;
            status_bar = status_bar.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(6.0))
                    .child(SharedString::from(format!(
                        "{}: {pct}% ({}/s)",
                        t(locale, TextKey::TransferQueue),
                        format_size(prog.bytes_per_sec)
                    )))
                    .child(
                        div()
                            .id("tx-pause")
                            .cursor_pointer()
                            .text_color(pal.accent)
                            .child(if is_paused {
                                t(locale, TextKey::Resume)
                            } else {
                                t(locale, TextKey::Pause)
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_this, _ev, _w, cx| {
                                    if ctrl_toggle.is_paused() {
                                        ctrl_toggle.resume();
                                    } else {
                                        ctrl_toggle.pause();
                                    }
                                    cx.notify();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .id("tx-cancel")
                            .cursor_pointer()
                            .text_color(pal.danger)
                            .child(t(locale, TextKey::Cancel))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |_this, _ev, _w, cx| {
                                    ctrl_cancel.cancel();
                                    cx.notify();
                                }),
                            ),
                    ),
            );
        }

        let modal = self.render_modal(window, pal, cx);

        div()
            .id("rc-root")
            .track_focus(&self.focus_handle)
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .font_family(ui_font)
            .bg(pal.bg_window)
            .on_modifiers_changed(
                cx.listener(|this, ev: &gpui::ModifiersChangedEvent, _w, _cx| {
                    this.active_modifiers = ev.modifiers;
                }),
            )
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, window, cx| {
                this.active_modifiers = ev.keystroke.modifiers;
                let key = ev.keystroke.key.as_str();
                let m = &ev.keystroke.modifiers;

                if key == "escape" {
                    if !matches!(this.modal, ActiveModal::None) {
                        this.stop_search();
                        this.close_modal(window, cx);
                    } else if this.quick_filter_visible {
                        this.quick_filter_visible = false;
                        this.quick_filter_input
                            .update(cx, |s, cx| s.set_value("", window, cx));
                        this.model.active_pane_mut().set_quick_filter(String::new());
                        window.focus(&this.focus_handle, cx);
                    } else {
                        this.model.active_pane_mut().set_quick_filter(String::new());
                        this.model.active_pane_mut().clear_selection();
                    }
                    cx.notify();
                    return;
                }

                // Special F2 toggle inside Rename modal: stem <-> full filename selection.
                if key == "f2" {
                    if let ActiveModal::Rename {
                        is_dir,
                        stem_selected,
                        ..
                    } = &mut this.modal
                    {
                        let toggle = !*stem_selected;
                        *stem_selected = toggle;
                        let is_dir = *is_dir;
                        this.modal_text_input.update(cx, |s, cx| {
                            let val = s.value().to_string();
                            if toggle {
                                let r = rename_stem_range(&val, is_dir);
                                s.set_selected_range(r.start..r.end, cx);
                            } else {
                                s.set_selected_range(0..val.len(), cx);
                            }
                        });
                        cx.notify();
                        return;
                    }
                }

                // Let native IME Input widgets handle all keys when focused or when a modal is open.
                if this.any_input_focused(window, cx) || !matches!(this.modal, ActiveModal::None) {
                    return;
                }

                let pane = this.model.active;
                if key == "tab" {
                    this.model.switch_active();
                } else if key == "enter" {
                    this.open_cursor_entry(pane);
                } else if key == "backspace" {
                    let mut q = this.model.pane(pane).quick_filter.clone();
                    if !q.is_empty() {
                        q.pop();
                        this.model.pane_mut(pane).set_quick_filter(q);
                    } else {
                        this.navigate_up(pane);
                    }
                } else if key == "up" {
                    this.model.pane_mut(pane).move_cursor(-1);
                } else if key == "down" {
                    this.model.pane_mut(pane).move_cursor(1);
                } else if key == "home" {
                    this.model.pane_mut(pane).cursor_index = 0;
                } else if key == "end" {
                    let len = this.model.pane(pane).visible_len();
                    this.model.pane_mut(pane).cursor_index = len.saturating_sub(1);
                } else if key == "pageup" {
                    this.model.pane_mut(pane).move_cursor(-20);
                } else if key == "pagedown" {
                    this.model.pane_mut(pane).move_cursor(20);
                } else if key == "space" {
                    if let Some(dir) = this.model.pane_mut(pane).toggle_select_and_advance() {
                        this.measure_folder(pane, dir);
                    }
                } else if key == "f2" {
                    if let Some(entry) = this.model.pane(pane).cursor_entry().cloned() {
                        this.open_rename_modal(pane, &entry, window, cx);
                    }
                } else if key == "f4" && m.shift {
                    this.open_new_item_modal(pane, false, window, cx);
                } else if key == "f5" && !m.control {
                    let srcs = this.model.active_pane().effective_selection();
                    if let Some(dst) = this
                        .model
                        .opposite_pane()
                        .current_path()
                        .as_local()
                        .map(PathBuf::from)
                    {
                        this.start_transfer(TransferKind::Copy, srcs, dst);
                    }
                } else if key == "f6" {
                    let srcs = this.model.active_pane().effective_selection();
                    if let Some(dst) = this
                        .model
                        .opposite_pane()
                        .current_path()
                        .as_local()
                        .map(PathBuf::from)
                    {
                        this.start_transfer(TransferKind::Move, srcs, dst);
                    }
                } else if key == "f7" {
                    this.open_new_item_modal(pane, true, window, cx);
                } else if key == "delete" {
                    this.delete_selected(m.shift);
                } else if m.alt && key == "left" {
                    this.go_back(pane);
                } else if m.alt && key == "right" {
                    this.go_forward(pane);
                } else if m.control && key == "left" {
                    if let Some(entry) = this.model.pane(PaneId::Right).cursor_entry().cloned() {
                        if entry.is_dir() {
                            this.navigate_pane(PaneId::Left, VfsPath::Local(entry.path));
                        }
                    }
                } else if m.control && key == "right" {
                    if let Some(entry) = this.model.pane(PaneId::Left).cursor_entry().cloned() {
                        if entry.is_dir() {
                            this.navigate_pane(PaneId::Right, VfsPath::Local(entry.path));
                        }
                    }
                } else if m.control && key == "," {
                    this.open_settings_modal(window, cx);
                } else if m.control && key == "f" && !m.shift || key == "/" && !m.control {
                    this.quick_filter_visible = true;
                    let cur_q = this.model.pane(pane).quick_filter.clone();
                    this.quick_filter_input.update(cx, |s, cx| {
                        s.set_value(cur_q, window, cx);
                        s.focus(window, cx);
                    });
                } else if m.control && key == "f" && m.shift {
                    this.open_global_search(window, cx);
                } else if m.control && key == "a" {
                    this.model.pane_mut(pane).select_all();
                } else if m.control && key == "c" {
                    this.copy_or_cut_clipboard(ClipboardOp::Copy);
                } else if m.control && key == "x" {
                    this.copy_or_cut_clipboard(ClipboardOp::Cut);
                } else if m.control && key == "v" {
                    this.paste_clipboard();
                } else if m.control && key == "d" {
                    this.modal = ActiveModal::Hotlist;
                } else if m.control && key == "l" {
                    this.open_address_bar(pane, window, cx);
                } else if m.control && key == "r" && !m.shift {
                    this.reload_pane(pane);
                } else if m.control && key == "r" && m.shift {
                    let idx = this.model.pane(pane).tabs.active_index();
                    if this.model.pane_mut(pane).tabs.click_tab_header(idx) {
                        this.reload_pane(pane);
                    }
                } else if m.control && key == "h" {
                    let v = !this.config.show_hidden;
                    this.config.show_hidden = v;
                    this.model.left.show_hidden = v;
                    this.model.right.show_hidden = v;
                    this.reload_pane(PaneId::Left);
                    this.reload_pane(PaneId::Right);
                } else if m.control && key == "t" && !m.shift {
                    let p = this.model.pane(pane).current_path().clone();
                    this.model.pane_mut(pane).tabs.open_tab(p, true);
                } else if m.control && key == "t" && m.shift {
                    if this.model.pane_mut(pane).tabs.reopen_closed_tab().is_some() {
                        this.reload_pane(pane);
                    }
                } else if m.control && key == "w" {
                    let idx = this.model.pane(pane).tabs.active_index();
                    if let TabCloseResult::Closed(_) = this.model.pane_mut(pane).tabs.close_tab(idx)
                    {
                        this.reload_pane(pane);
                    }
                } else if !m.control && !m.alt && key.len() == 1 {
                    let mut q = this.model.pane(pane).quick_filter.clone();
                    q.push_str(key);
                    this.model.pane_mut(pane).set_quick_filter(q);
                }
                cx.notify();
            }))
            .child(toolbar)
            .child(body)
            .child(status_bar)
            .when_some(modal, |d, m| d.child(m))
    }
}
