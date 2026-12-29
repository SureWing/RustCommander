use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use flume::{Receiver, Sender};
use gpui::{
    div, prelude::*, px, uniform_list, App, ClipboardItem, Context, ExternalPaths, FocusHandle,
    Focusable, Modifiers, MouseButton, NavigationDirection, Pixels, Point, SharedString, Window,
};
use rc_core::{
    atomic_write_toml, calculate_folder_size, generate_copy_name, hits_to_virtual_entries,
    rename_stem_range, resolve_drop_intent, t, AppConfig, BuiltinSearchEngine, ConflictChoice,
    ConflictDecision, ConflictInfo, DirectoryWatcher, DragButton, DragModifiers, DropIntent,
    DropTargetKind, DualPaneModel, ExtensionColumnMode, HitTestMode, HotlistConfig, KeymapConfig,
    Locale, PaneId, PaneState, PaneTabManager, PersistedTabs, PortablePaths, SearchEvent,
    SearchHit, SearchQuery, SortDirection, SortField, SortSpec, SplitLayout, TabCloseResult,
    TabColor, TabLockMode, TextKey, ThemeMode, TransferControl, TransferEngine, TransferEvent,
    TransferJob, TransferKind, TransferProgress, TransferStatus, WatchEvent,
};
use rc_platform::{
    list_drives, open_default, open_terminal_at, read_file_clipboard, reveal_in_system_explorer,
    trash_paths, write_file_clipboard, ClipboardFiles, ClipboardOp, DriveInfo, EverythingClient,
    InstanceMessage,
};
use rc_vfs::{FileEntry, FileSystem, LocalFs, ReadDirOptions, VfsPath, VirtualListFs};

use crate::pane_view::{
    breadcrumb_segments, format_modified, format_size, tab_lock_badge, FileDragPayload,
};
use crate::theme::{tab_color_hsla, Palette};

#[derive(Debug)]
enum UiMessage {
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
    FsChanged(PathBuf),
    IncomingInstancePaths(Vec<PathBuf>),
}

#[derive(Debug, Clone)]
enum ActiveModal {
    None,
    Conflict {
        info: ConflictInfo,
        respond: Sender<ConflictDecision>,
        apply_to_all: bool,
    },
    Search {
        query: String,
        content_query: String,
        active_field: usize, // 0 = name, 1 = content
        hits: Vec<SearchHit>,
        searching: bool,
    },
    Rename {
        pane: PaneId,
        target_path: PathBuf,
        is_dir: bool,
        text: String,
        selected_range: Option<(usize, usize)>,
    },
    NewItem {
        pane: PaneId,
        is_dir: bool,
        text: String,
    },
    AddressBar {
        pane: PaneId,
        text: String,
    },
    TabAlias {
        pane: PaneId,
        tab_index: usize,
        text: String,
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
    focus_handle: FocusHandle,
    active_modifiers: Modifiers,
    rt: tokio::runtime::Handle,
    msg_tx: Sender<UiMessage>,
    msg_rx: Receiver<UiMessage>,
    _watcher: Option<DirectoryWatcher>,
    active_transfer: Option<(TransferProgress, TransferControl)>,
    next_job_id: u64,
    search_cancel: Option<Arc<AtomicBool>>,
    modal: ActiveModal,
    status_note: String,
    item_click_consumed_pos: Option<Point<Pixels>>,
    last_empty_click: Option<(PaneId, Instant, Point<Pixels>)>,
    last_item_click: Option<(PaneId, PathBuf, Instant)>,
}

impl Focusable for RustCommanderWorkspace {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl RustCommanderWorkspace {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        config: AppConfig,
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

        let focus_handle = cx.focus_handle();
        window.focus(&focus_handle, cx);

        // Wake the GPUI view immediately whenever any background worker emits a message.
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
            UiMessage::Search(ev) => {
                if let ActiveModal::Search {
                    hits, searching, ..
                } = &mut self.modal
                {
                    match ev {
                        SearchEvent::Hit(h) => {
                            if hits.len() < 200 {
                                hits.push(h);
                            }
                        }
                        SearchEvent::Done { scanned, matched } => {
                            *searching = false;
                            self.status_note = format!("Search done: {matched} / {scanned}");
                        }
                        SearchEvent::Error(e) => {
                            *searching = false;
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

    fn refresh_drives(&self) {
        let tx = self.msg_tx.clone();
        self.rt.spawn_blocking(move || {
            let _ = tx.send(UiMessage::DrivesLoaded(list_drives()));
        });
    }

    fn sync_watched_dirs(&mut self) {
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

    fn reload_pane(&mut self, pane: PaneId) {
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

    fn navigate_pane(&mut self, pane: PaneId, target: VfsPath) {
        self.model.active = pane;
        let state = self.model.pane_mut(pane);
        state.tabs.navigate(target);
        state.quick_filter.clear();
        state.selected_paths.clear();
        self.reload_pane(pane);
        self.sync_watched_dirs();
        self.persist_state();
    }

    fn navigate_up(&mut self, pane: PaneId) {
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

    fn persist_state(&self) {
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

    fn start_transfer(&mut self, kind: TransferKind, sources: Vec<PathBuf>, dst_dir: PathBuf) {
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
        self.rt.spawn_blocking(move || {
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

    fn copy_or_cut_clipboard(&mut self, op: ClipboardOp) {
        let paths = self.model.active_pane().effective_selection();
        if paths.is_empty() {
            return;
        }
        match write_file_clipboard(&ClipboardFiles { op, paths }) {
            Ok(()) => self.status_note = "Clipboard updated".into(),
            Err(e) => self.status_note = e.to_string(),
        }
    }

    fn paste_clipboard(&mut self) {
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

    fn delete_selected(&mut self, permanent: bool) {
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

    fn open_rename_modal(&mut self, pane: PaneId, entry: &FileEntry) {
        let range = rename_stem_range(&entry.name, entry.is_dir());
        self.modal = ActiveModal::Rename {
            pane,
            target_path: entry.path.clone(),
            is_dir: entry.is_dir(),
            text: entry.name.clone(),
            selected_range: Some((range.start, range.end)),
        };
    }

    fn open_new_item_modal(&mut self, pane: PaneId, is_dir: bool) {
        self.modal = ActiveModal::NewItem {
            pane,
            is_dir,
            text: String::new(),
        };
    }

    fn open_address_bar(&mut self, pane: PaneId) {
        let text = self.model.pane(pane).current_path().display_path();
        self.modal = ActiveModal::AddressBar { pane, text };
    }

    fn open_global_search(&mut self) {
        self.modal = ActiveModal::Search {
            query: String::new(),
            content_query: String::new(),
            active_field: 0,
            hits: Vec::new(),
            searching: false,
        };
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

    fn submit_modal(&mut self) {
        let modal = std::mem::replace(&mut self.modal, ActiveModal::None);
        match modal {
            ActiveModal::Rename {
                pane,
                target_path,
                text,
                ..
            } => {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    if let Some(parent) = target_path.parent() {
                        let new_path = parent.join(trimmed);
                        match std::fs::rename(&target_path, &new_path) {
                            Ok(()) => {
                                self.model.pane_mut(pane).pending_cursor_name =
                                    Some(trimmed.to_string());
                                self.reload_pane(pane);
                            }
                            Err(e) => self.status_note = e.to_string(),
                        }
                    }
                }
            }
            ActiveModal::NewItem { pane, is_dir, text } => {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    if let Some(base) = self.model.pane(pane).current_path().as_local() {
                        let target = base.join(trimmed);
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
                                self.model.pane_mut(pane).pending_cursor_name =
                                    Some(trimmed.to_string());
                                self.reload_pane(pane);
                            }
                            Err(e) => self.status_note = e.to_string(),
                        }
                    }
                }
            }
            ActiveModal::AddressBar { pane, text } => {
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    let p = PathBuf::from(trimmed);
                    if p.exists() {
                        self.navigate_pane(pane, VfsPath::Local(p));
                    } else {
                        self.status_note = format!("Path not found: {trimmed}");
                    }
                }
            }
            ActiveModal::TabAlias {
                pane,
                tab_index,
                text,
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
                        let trimmed = text.trim();
                        tab.alias = if trimmed.is_empty() {
                            None
                        } else {
                            Some(trimmed.to_string())
                        };
                        tab.color = color;
                    }
                    self.persist_state();
                }
            }
            ActiveModal::Search {
                query,
                content_query,
                ..
            } => {
                self.run_global_search(query, content_query);
            }
            other => {
                self.modal = other;
            }
        }
    }

    fn handle_modal_key(&mut self, ev: &gpui::KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if matches!(self.modal, ActiveModal::None) {
            return false;
        }
        let key = ev.keystroke.key.as_str();
        let m = &ev.keystroke.modifiers;

        if key == "escape" {
            self.modal = ActiveModal::None;
            return true;
        }
        if key == "enter" {
            self.submit_modal();
            return true;
        }

        // Special F2 toggle inside Rename modal: stem <-> full filename selection.
        if key == "f2" {
            if let ActiveModal::Rename {
                is_dir,
                text,
                selected_range,
                ..
            } = &mut self.modal
            {
                let stem = rename_stem_range(text, *is_dir);
                *selected_range = if *selected_range == Some((stem.start, stem.end)) {
                    Some((0, text.len()))
                } else {
                    Some((stem.start, stem.end))
                };
                return true;
            }
        }

        if key == "tab" {
            if let ActiveModal::Search { active_field, .. } = &mut self.modal {
                *active_field = 1 - *active_field;
                return true;
            }
        }

        let paste_text = if m.control && key == "v" {
            cx.read_from_clipboard().and_then(|item| item.text())
        } else {
            None
        };

        let edit_text = |text: &mut String, sel: &mut Option<(usize, usize)>| {
            if let Some(p) = &paste_text {
                if let Some((a, b)) = sel.take() {
                    if a <= b && b <= text.len() {
                        text.replace_range(a..b, p);
                    } else {
                        text.push_str(p);
                    }
                } else {
                    text.push_str(p);
                }
            } else if key == "backspace" {
                if let Some((a, b)) = sel.take() {
                    if a <= b && b <= text.len() {
                        text.replace_range(a..b, "");
                    }
                } else {
                    text.pop();
                }
            } else if !m.control && !m.alt {
                let inserted = ev.keystroke.key_char.as_deref().or_else(|| {
                    if key.len() == 1 {
                        Some(key)
                    } else {
                        None
                    }
                });
                if let Some(ch) = inserted {
                    if let Some((a, b)) = sel.take() {
                        if a <= b && b <= text.len() {
                            text.replace_range(a..b, ch);
                            return;
                        }
                    }
                    text.push_str(ch);
                }
            }
        };

        match &mut self.modal {
            ActiveModal::Rename {
                text,
                selected_range,
                ..
            } => {
                edit_text(text, selected_range);
                true
            }
            ActiveModal::NewItem { text, .. }
            | ActiveModal::AddressBar { text, .. }
            | ActiveModal::TabAlias { text, .. } => {
                let mut none = None;
                edit_text(text, &mut none);
                true
            }
            ActiveModal::Search {
                query,
                content_query,
                active_field,
                ..
            } => {
                let mut none = None;
                if *active_field == 0 {
                    edit_text(query, &mut none);
                } else {
                    edit_text(content_query, &mut none);
                }
                true
            }
            _ => false,
        }
    }

    fn run_global_search(&mut self, name_query: String, content_query: String) {
        if let Some(prev) = self.search_cancel.take() {
            prev.store(true, Ordering::Relaxed);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.search_cancel = Some(cancel.clone());
        let root = self
            .model
            .active_pane()
            .current_path()
            .as_local()
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"));

        let everything_instance = self.config.everything_instance.clone();
        let tx = self.msg_tx.clone();
        let q = SearchQuery {
            root,
            name_pattern: name_query.clone(),
            content_pattern: if content_query.trim().is_empty() {
                None
            } else {
                Some(content_query.clone())
            },
            use_regex: false,
            case_sensitive: false,
            max_results: 2_000,
        };
        self.modal = ActiveModal::Search {
            query: name_query.clone(),
            content_query,
            active_field: 0,
            hits: Vec::new(),
            searching: true,
        };

        self.rt.spawn_blocking(move || {
            if q.content_pattern.is_none() && !name_query.trim().is_empty() {
                if let Some(found) = EverythingClient::probe_and_search(
                    &name_query,
                    everything_instance.as_deref(),
                    2_000,
                ) {
                    let count = found.len();
                    for p in found.into_iter().take(200) {
                        if let Ok(entry) = LocalFs::stat_sync(&p) {
                            let _ = tx.send(UiMessage::Search(SearchEvent::Hit(SearchHit {
                                entry,
                                matched_line: None,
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
            let rx = BuiltinSearchEngine::spawn(q, cancel);
            while let Ok(ev) = rx.recv() {
                if tx.send(UiMessage::Search(ev)).is_err() {
                    break;
                }
            }
        });
    }

    fn feed_search_to_panel(&mut self) {
        if let ActiveModal::Search { query, hits, .. } = &self.modal {
            let id = format!("search-{}", uuid::Uuid::new_v4());
            let title = if query.is_empty() {
                "Results".into()
            } else {
                format!("Search: {query}")
            };
            let entries = hits_to_virtual_entries(hits.clone());
            self.virtual_lists.insert(&id, entries);
            self.modal = ActiveModal::None;
            self.navigate_pane(self.model.active, VfsPath::VirtualList { id, title });
        }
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
        let drives = self.drives.clone();
        let hotlist = self.hotlist.items.clone();

        div()
            .flex()
            .flex_col()
            .w(px(180.0))
            .h_full()
            .p(px(6.0))
            .gap(px(4.0))
            .bg(pal.bg_header)
            .border_r_1()
            .border_color(pal.border)
            .overflow_hidden()
            .child(
                div()
                    .text_size(px(11.0))
                    .text_color(pal.text_muted)
                    .px(px(4.0))
                    .child(t(locale, TextKey::DrivesSection)),
            )
            .children(drives.into_iter().enumerate().map(|(i, d)| {
                let p = d.path.clone();
                div()
                    .id(SharedString::from(format!("sb-drv-{i}")))
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(3.0))
                    .hover(|s| s.bg(pal.bg_row_hover))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(pal.text_primary)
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
                    .text_size(px(11.0))
                    .text_color(pal.text_muted)
                    .px(px(4.0))
                    .child(t(locale, TextKey::HotlistSection)),
            )
            .children(hotlist.into_iter().enumerate().map(|(i, item)| {
                let p = item.path.clone();
                div()
                    .id(SharedString::from(format!("sb-hl-{i}")))
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(3.0))
                    .hover(|s| s.bg(pal.bg_row_hover))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .text_color(pal.text_primary)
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
            .h(px(28.0))
            .bg(pal.bg_tab_inactive)
            .border_b_1()
            .border_color(pal.border)
            .overflow_hidden();

        for (idx, tab) in tabs_snapshot.iter().enumerate() {
            let is_cur = idx == active_tab_idx;
            let tab_id = tab.id;
            let drop_dir = tab.current_path.as_local().map(PathBuf::from);
            let title = format!("{}{}", tab_lock_badge(tab.lock_mode), tab.display_title());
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
                .text_size(px(12.0))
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

        // Breadcrumb bar (+ clickable trailing space to open editable address bar)
        let mut bread = div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(2.0))
            .w_full()
            .h(px(26.0))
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
                        .text_size(px(11.0))
                        .text_color(pal.text_muted)
                        .child(">"),
                );
            }
            bread = bread.child(
                div()
                    .id(SharedString::from(format!("bc-{pane:?}-{i}")))
                    .px(px(4.0))
                    .rounded(px(3.0))
                    .text_size(px(12.0))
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
                    cx.listener(move |this, _ev, _w, cx| {
                        this.open_address_bar(pane);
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
            .h(px(24.0))
            .px(px(8.0))
            .bg(pal.bg_header)
            .border_b_1()
            .border_color(pal.border)
            .text_size(px(11.0))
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
                    .w(px(84.0))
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
                    .w(px(124.0))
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
                                .w_full()
                                .h(px(row_h))
                                .px(px(8.0))
                                .bg(bg)
                                .text_size(px(13.0))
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
                                .child("[..]")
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
                    let icon = if entry.is_dir() { "[D]" } else { "   " };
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
                        .gap(px(4.0))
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
                            div()
                                .text_size(px(11.0))
                                .text_color(if is_dir { pal.warning } else { pal.text_muted })
                                .child(icon),
                        )
                        .child(
                            div()
                                .text_size(px(13.0))
                                .text_color(pal.text_primary)
                                .child(SharedString::from(display_name)),
                        );

                    // DOpus/XYplorer NameOnly mode: do NOT consume trailing clicks so they
                    // bubble to `list_area` where double-clicking anywhere navigates up.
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
                                        .text_size(px(12.0))
                                        .text_color(pal.text_secondary)
                                        .child(SharedString::from(entry.extension.clone())),
                                )
                            })
                            .child(
                                div()
                                    .w(px(84.0))
                                    .text_right()
                                    .text_size(px(12.0))
                                    .text_color(pal.text_secondary)
                                    .child(SharedString::from(size_str)),
                            )
                            .child(
                                div()
                                    .w(px(124.0))
                                    .pl(px(8.0))
                                    .text_size(px(11.0))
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
                        .text_size(px(11.0))
                        .text_color(pal.text_primary)
                        .child(SharedString::from(err)),
                )
            })
            .when(!filter_text.is_empty() || loading, |d| {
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
                        .text_size(px(11.0))
                        .text_color(pal.accent)
                        .child(SharedString::from(text)),
                )
            })
    }

    fn render_modal(
        &mut self,
        window: &Window,
        pal: Palette,
        cx: &mut Context<Self>,
    ) -> Option<impl IntoElement> {
        let locale = self.config.locale;
        match self.modal.clone() {
            ActiveModal::None => None,
            ActiveModal::Conflict {
                info,
                respond,
                apply_to_all,
            } => {
                let make_btn =
                    |label: &'static str, choice: ConflictChoice, cx: &mut Context<Self>| {
                        let r = respond.clone();
                        div()
                            .id(SharedString::from(format!("cf-{choice:?}")))
                            .px(px(10.0))
                            .py(px(4.0))
                            .rounded(px(4.0))
                            .bg(pal.bg_button)
                            .hover(|s| s.bg(pal.bg_button_hover))
                            .cursor_pointer()
                            .text_size(px(12.0))
                            .text_color(pal.text_primary)
                            .child(label)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _ev, _w, cx| {
                                    let _ = r.send(ConflictDecision {
                                        choice,
                                        apply_to_all,
                                    });
                                    this.modal = ActiveModal::None;
                                    cx.notify();
                                }),
                            )
                    };
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.5))
                        .child(
                            div()
                                .w(px(500.0))
                                .p(px(16.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border_active)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(14.0))
                                        .text_color(pal.text_primary)
                                        .child(t(locale, TextKey::ConflictTitle)),
                                )
                                .child(
                                    div()
                                        .text_size(px(12.0))
                                        .text_color(pal.text_secondary)
                                        .child(SharedString::from(format!(
                                            "{} ({}, {})\n-> {} ({}, {})",
                                            info.source.display(),
                                            format_size(info.src_size),
                                            format_modified(info.src_modified),
                                            info.destination.display(),
                                            format_size(info.dst_size),
                                            format_modified(info.dst_modified),
                                        ))),
                                )
                                .child(
                                    div()
                                        .id("cf-all")
                                        .flex()
                                        .flex_row()
                                        .items_center()
                                        .gap(px(6.0))
                                        .cursor_pointer()
                                        .text_size(px(12.0))
                                        .text_color(pal.text_primary)
                                        .child(if apply_to_all { "[x]" } else { "[ ]" })
                                        .child(t(locale, TextKey::ApplyToAll))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _ev, _w, cx| {
                                                if let ActiveModal::Conflict {
                                                    apply_to_all, ..
                                                } = &mut this.modal
                                                {
                                                    *apply_to_all = !*apply_to_all;
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(6.0))
                                        .child(make_btn(
                                            t(locale, TextKey::Overwrite),
                                            ConflictChoice::Overwrite,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::Skip),
                                            ConflictChoice::Skip,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::AutoRename),
                                            ConflictChoice::AutoRename,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::OverwriteIfNewer),
                                            ConflictChoice::OverwriteIfNewer,
                                            cx,
                                        ))
                                        .child(make_btn(
                                            t(locale, TextKey::Cancel),
                                            ConflictChoice::Cancel,
                                            cx,
                                        )),
                                ),
                        ),
                )
            }
            ActiveModal::Rename { text, .. }
            | ActiveModal::NewItem { text, .. }
            | ActiveModal::AddressBar { text, .. } => {
                let title_key = match &self.modal {
                    ActiveModal::Rename { .. } => TextKey::RenameTitle,
                    ActiveModal::NewItem { is_dir: true, .. } => TextKey::NewFolderTitle,
                    ActiveModal::NewItem { is_dir: false, .. } => TextKey::NewFileTitle,
                    _ => TextKey::AddressBarTitle,
                };
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                        .child(
                            div()
                                .w(px(460.0))
                                .p(px(14.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border_active)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(pal.text_primary)
                                        .child(t(locale, title_key)),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(8.0))
                                        .py(px(6.0))
                                        .rounded(px(4.0))
                                        .bg(pal.bg_header)
                                        .border_1()
                                        .border_color(pal.accent)
                                        .text_size(px(13.0))
                                        .text_color(pal.text_primary)
                                        .child(SharedString::from(format!("{text}|"))),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("mdl-ok")
                                                .px(px(12.0))
                                                .py(px(4.0))
                                                .rounded(px(4.0))
                                                .bg(pal.accent)
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .text_color(pal.text_primary)
                                                .child(t(locale, TextKey::Confirm))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _ev, _w, cx| {
                                                        this.submit_modal();
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("mdl-cancel")
                                                .px(px(12.0))
                                                .py(px(4.0))
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .text_color(pal.text_secondary)
                                                .child(t(locale, TextKey::Cancel))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _ev, _w, cx| {
                                                        this.modal = ActiveModal::None;
                                                        cx.notify();
                                                    }),
                                                ),
                                        ),
                                ),
                        ),
                )
            }
            ActiveModal::TabAlias { text, color, .. } => {
                let colors = [
                    TabColor::None,
                    TabColor::Blue,
                    TabColor::Green,
                    TabColor::Amber,
                    TabColor::Red,
                    TabColor::Purple,
                    TabColor::Teal,
                ];
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                        .child(
                            div()
                                .w(px(380.0))
                                .p(px(14.0))
                                .rounded(px(8.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border_active)
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .child(
                                    div()
                                        .text_size(px(13.0))
                                        .text_color(pal.text_primary)
                                        .child(t(locale, TextKey::TabAliasTitle)),
                                )
                                .child(
                                    div()
                                        .w_full()
                                        .px(px(8.0))
                                        .py(px(6.0))
                                        .rounded(px(4.0))
                                        .bg(pal.bg_header)
                                        .border_1()
                                        .border_color(pal.accent)
                                        .text_size(px(13.0))
                                        .text_color(pal.text_primary)
                                        .child(SharedString::from(format!("{text}|"))),
                                )
                                .child(div().flex().flex_row().gap(px(8.0)).children(
                                    colors.into_iter().map(|c| {
                                        let is_sel = c == color;
                                        let sw = tab_color_hsla(c).unwrap_or(pal.text_muted);
                                        div()
                                            .id(SharedString::from(format!("tc-{c:?}")))
                                            .w(px(20.0))
                                            .h(px(20.0))
                                            .rounded_full()
                                            .bg(sw)
                                            .when(is_sel, |d| {
                                                d.border_2().border_color(pal.text_primary)
                                            })
                                            .cursor_pointer()
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _ev, _w, cx| {
                                                    if let ActiveModal::TabAlias {
                                                        color: cur,
                                                        ..
                                                    } = &mut this.modal
                                                    {
                                                        *cur = c;
                                                    }
                                                    cx.notify();
                                                }),
                                            )
                                    }),
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .flex_row()
                                        .gap(px(8.0))
                                        .child(
                                            div()
                                                .id("ta-ok")
                                                .px(px(12.0))
                                                .py(px(4.0))
                                                .rounded(px(4.0))
                                                .bg(pal.accent)
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .text_color(pal.text_primary)
                                                .child(t(locale, TextKey::Confirm))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _ev, _w, cx| {
                                                        this.submit_modal();
                                                        cx.notify();
                                                    }),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id("ta-cancel")
                                                .px(px(12.0))
                                                .py(px(4.0))
                                                .cursor_pointer()
                                                .text_size(px(12.0))
                                                .text_color(pal.text_secondary)
                                                .child(t(locale, TextKey::Cancel))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(|this, _ev, _w, cx| {
                                                        this.modal = ActiveModal::None;
                                                        cx.notify();
                                                    }),
                                                ),
                                        ),
                                ),
                        ),
                )
            }
            ActiveModal::ContextMenu {
                pane,
                target,
                tab_index,
                position,
            } => {
                let vp = window.viewport_size();
                let menu_w = 250.0_f32;
                let est_h = if target.is_some() {
                    260.0_f32
                } else {
                    165.0_f32
                };
                let x = f32::from(position.x)
                    .min((f32::from(vp.width) - menu_w - 8.0).max(8.0))
                    .max(8.0);
                let y = f32::from(position.y)
                    .min((f32::from(vp.height) - est_h - 8.0).max(8.0))
                    .max(8.0);
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _ev, _w, cx| {
                                this.modal = ActiveModal::None;
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .absolute()
                                .left(px(x))
                                .top(px(y))
                                .w(px(menu_w))
                                .p(px(6.0))
                                .rounded(px(6.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border)
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .when_some(tab_index, |d, t_idx| {
                                    let cur_alias = self
                                        .model
                                        .pane(pane)
                                        .tabs
                                        .tabs()
                                        .get(t_idx)
                                        .and_then(|t| t.alias.clone())
                                        .unwrap_or_default();
                                    let cur_color = self
                                        .model
                                        .pane(pane)
                                        .tabs
                                        .tabs()
                                        .get(t_idx)
                                        .map(|t| t.color)
                                        .unwrap_or(TabColor::None);
                                    d.child(menu_item(
                                        "ctx-lock",
                                        t(locale, TextKey::BtnLockTab),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            if let Some(id) = this
                                                .model
                                                .pane(pane)
                                                .tabs
                                                .tabs()
                                                .get(t_idx)
                                                .map(|t| t.id)
                                            {
                                                if let Some(tm) =
                                                    this.model.pane_mut(pane).tabs.tab_by_id_mut(id)
                                                {
                                                    tm.set_lock_mode(TabLockMode::Locked);
                                                    tm.color = TabColor::Amber;
                                                }
                                            }
                                            this.modal = ActiveModal::None;
                                            this.reload_pane(pane);
                                            this.sync_watched_dirs();
                                            this.persist_state();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-lock-allow",
                                        t(locale, TextKey::BtnLockAllowDir),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            if let Some(id) = this
                                                .model
                                                .pane(pane)
                                                .tabs
                                                .tabs()
                                                .get(t_idx)
                                                .map(|t| t.id)
                                            {
                                                if let Some(tm) =
                                                    this.model.pane_mut(pane).tabs.tab_by_id_mut(id)
                                                {
                                                    tm.set_lock_mode(
                                                        TabLockMode::LockedAllowDirChange,
                                                    );
                                                    tm.color = TabColor::Blue;
                                                }
                                            }
                                            this.modal = ActiveModal::None;
                                            this.reload_pane(pane);
                                            this.sync_watched_dirs();
                                            this.persist_state();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-unlock",
                                        t(locale, TextKey::BtnUnlockTab),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            if let Some(id) = this
                                                .model
                                                .pane(pane)
                                                .tabs
                                                .tabs()
                                                .get(t_idx)
                                                .map(|t| t.id)
                                            {
                                                if let Some(tm) =
                                                    this.model.pane_mut(pane).tabs.tab_by_id_mut(id)
                                                {
                                                    tm.set_lock_mode(TabLockMode::Unlocked);
                                                    tm.color = TabColor::None;
                                                }
                                            }
                                            this.modal = ActiveModal::None;
                                            this.persist_state();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-alias",
                                        t(locale, TextKey::BtnSetAlias),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            this.modal = ActiveModal::TabAlias {
                                                pane,
                                                tab_index: t_idx,
                                                text: cur_alias.clone(),
                                                color: cur_color,
                                            };
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-close-tab",
                                        t(locale, TextKey::BtnCloseTab),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            if let TabCloseResult::Closed(_) =
                                                this.model.pane_mut(pane).tabs.close_tab(t_idx)
                                            {
                                                this.reload_pane(pane);
                                                this.persist_state();
                                            }
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                })
                                .when_some(target, |d, path| {
                                    let p_open = path.clone();
                                    let p_ren = path.clone();
                                    let p_copy = path.clone();
                                    let p_term = path.clone();
                                    let p_rev = path.clone();
                                    let p_sys = path.clone();
                                    d.child(menu_item(
                                        "ctx-open",
                                        t(locale, TextKey::BtnOpen),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            if p_open.is_dir() {
                                                this.navigate_pane(
                                                    pane,
                                                    VfsPath::Local(p_open.clone()),
                                                );
                                            } else {
                                                let _ = open_default(&p_open);
                                            }
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-clip-copy",
                                        t(locale, TextKey::BtnCopy),
                                        pal,
                                        cx.listener(|this, _ev, _w, cx| {
                                            this.copy_or_cut_clipboard(ClipboardOp::Copy);
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-clip-cut",
                                        t(locale, TextKey::BtnCut),
                                        pal,
                                        cx.listener(|this, _ev, _w, cx| {
                                            this.copy_or_cut_clipboard(ClipboardOp::Cut);
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-clip-paste",
                                        t(locale, TextKey::BtnPaste),
                                        pal,
                                        cx.listener(|this, _ev, _w, cx| {
                                            this.paste_clipboard();
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-ren",
                                        t(locale, TextKey::BtnRename),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            if let Ok(entry) = LocalFs::stat_sync(&p_ren) {
                                                this.open_rename_modal(pane, &entry);
                                            } else {
                                                this.modal = ActiveModal::None;
                                            }
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-del",
                                        t(locale, TextKey::BtnDelete),
                                        pal,
                                        cx.listener(|this, _ev, _w, cx| {
                                            this.delete_selected(false);
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-copy-path",
                                        t(locale, TextKey::BtnCopyPath),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                p_copy.to_string_lossy().into_owned(),
                                            ));
                                            this.status_note = "Path copied".into();
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-term",
                                        t(locale, TextKey::BtnOpenTerminal),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            let dir = if p_term.is_dir() {
                                                p_term.as_path()
                                            } else {
                                                p_term.parent().unwrap_or(&p_term)
                                            };
                                            let _ = open_terminal_at(
                                                dir,
                                                this.config.custom_terminal.as_deref(),
                                            );
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "ctx-reveal",
                                        t(locale, TextKey::BtnSystemMenu),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            let _ = reveal_in_system_explorer(&p_rev);
                                            #[cfg(windows)]
                                            {
                                                let _ = rc_platform::show_native_context_menu(
                                                    0,
                                                    &[p_sys.clone()],
                                                    0,
                                                    0,
                                                );
                                            }
                                            let _ = &p_sys;
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    ))
                                }),
                        ),
                )
            }
            ActiveModal::RightDragMenu {
                sources,
                target_dir,
            } => {
                let s1 = sources.clone();
                let d1 = target_dir.clone();
                let s2 = sources;
                let d2 = target_dir;
                Some(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .bg(gpui::hsla(0.0, 0.0, 0.0, 0.35))
                        .child(
                            div()
                                .w(px(220.0))
                                .p(px(8.0))
                                .rounded(px(6.0))
                                .bg(pal.bg_panel)
                                .border_1()
                                .border_color(pal.border_active)
                                .flex()
                                .flex_col()
                                .gap(px(4.0))
                                .child(menu_item(
                                    "rd-copy",
                                    t(locale, TextKey::BtnCopy),
                                    pal,
                                    cx.listener(move |this, _ev, _w, cx| {
                                        this.start_transfer(
                                            TransferKind::Copy,
                                            s1.clone(),
                                            d1.clone(),
                                        );
                                        this.modal = ActiveModal::None;
                                        cx.notify();
                                    }),
                                ))
                                .child(menu_item(
                                    "rd-move",
                                    t(locale, TextKey::BtnMove),
                                    pal,
                                    cx.listener(move |this, _ev, _w, cx| {
                                        this.start_transfer(
                                            TransferKind::Move,
                                            s2.clone(),
                                            d2.clone(),
                                        );
                                        this.modal = ActiveModal::None;
                                        cx.notify();
                                    }),
                                ))
                                .child(menu_item(
                                    "rd-cancel",
                                    t(locale, TextKey::Cancel),
                                    pal,
                                    cx.listener(|this, _ev, _w, cx| {
                                        this.modal = ActiveModal::None;
                                        cx.notify();
                                    }),
                                )),
                        ),
                )
            }
            ActiveModal::Hotlist => Some(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::hsla(0.0, 0.0, 0.0, 0.35))
                    .child(
                        div()
                            .w(px(420.0))
                            .p(px(14.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_panel)
                            .border_1()
                            .border_color(pal.border_active)
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .text_color(pal.text_primary)
                                    .child(t(locale, TextKey::BtnHotlist)),
                            )
                            .children(self.hotlist.items.iter().enumerate().map(|(i, item)| {
                                let p = item.path.clone();
                                div()
                                    .id(SharedString::from(format!("hl-{i}")))
                                    .px(px(8.0))
                                    .py(px(4.0))
                                    .hover(|s| s.bg(pal.bg_row_hover))
                                    .cursor_pointer()
                                    .text_size(px(12.0))
                                    .text_color(pal.text_primary)
                                    .child(SharedString::from(format!(
                                        "{}  —  {}",
                                        item.title,
                                        p.display()
                                    )))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            this.navigate_pane(
                                                this.model.active,
                                                VfsPath::Local(p.clone()),
                                            );
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    )
                            }))
                            .child(menu_item(
                                "hl-add",
                                "+ Add current directory",
                                pal,
                                cx.listener(|this, _ev, _w, cx| {
                                    if let Some(p) =
                                        this.model.active_pane().current_path().as_local()
                                    {
                                        let title =
                                            this.model.active_pane().current_path().display_name();
                                        this.hotlist.add(title, p.to_path_buf());
                                        this.persist_state();
                                    }
                                    cx.notify();
                                }),
                            ))
                            .child(menu_item(
                                "hl-close",
                                t(locale, TextKey::Cancel),
                                pal,
                                cx.listener(|this, _ev, _w, cx| {
                                    this.modal = ActiveModal::None;
                                    cx.notify();
                                }),
                            )),
                    ),
            ),
            ActiveModal::Search {
                query,
                content_query,
                active_field,
                hits,
                searching,
            } => Some(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(gpui::hsla(0.0, 0.0, 0.0, 0.45))
                    .child(
                        div()
                            .w(px(580.0))
                            .max_h(px(480.0))
                            .p(px(14.0))
                            .rounded(px(8.0))
                            .bg(pal.bg_panel)
                            .border_1()
                            .border_color(pal.border_active)
                            .flex()
                            .flex_col()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .text_color(pal.text_primary)
                                    .child(format!(
                                        "{} ({} hits{})",
                                        t(locale, TextKey::BtnSearch),
                                        hits.len(),
                                        if searching { "..." } else { "" }
                                    )),
                            )
                            .child(
                                div()
                                    .id("srch-f-name")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(4.0))
                                    .bg(pal.bg_header)
                                    .border_1()
                                    .border_color(if active_field == 0 {
                                        pal.accent
                                    } else {
                                        pal.border
                                    })
                                    .text_size(px(12.0))
                                    .text_color(pal.text_primary)
                                    .child(SharedString::from(format!(
                                        "{}: {query}{}",
                                        t(locale, TextKey::NameLabel),
                                        if active_field == 0 { "|" } else { "" }
                                    )))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _ev, _w, cx| {
                                            if let ActiveModal::Search { active_field, .. } =
                                                &mut this.modal
                                            {
                                                *active_field = 0;
                                            }
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .id("srch-f-content")
                                    .px(px(8.0))
                                    .py(px(5.0))
                                    .rounded(px(4.0))
                                    .bg(pal.bg_header)
                                    .border_1()
                                    .border_color(if active_field == 1 {
                                        pal.accent
                                    } else {
                                        pal.border
                                    })
                                    .text_size(px(12.0))
                                    .text_color(pal.text_primary)
                                    .child(SharedString::from(format!(
                                        "{}: {content_query}{}",
                                        t(locale, TextKey::ContentLabel),
                                        if active_field == 1 { "|" } else { "" }
                                    )))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _ev, _w, cx| {
                                            if let ActiveModal::Search { active_field, .. } =
                                                &mut this.modal
                                            {
                                                *active_field = 1;
                                            }
                                            cx.notify();
                                        }),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .max_h(px(220.0))
                                    .overflow_hidden()
                                    .children(hits.into_iter().take(12).enumerate().map(
                                        |(i, hit)| {
                                            let p = hit.entry.path.clone();
                                            let name = hit.entry.name.clone();
                                            div()
                                                .id(SharedString::from(format!("srch-hit-{i}")))
                                                .px(px(6.0))
                                                .py(px(3.0))
                                                .hover(|s| s.bg(pal.bg_row_hover))
                                                .cursor_pointer()
                                                .text_size(px(11.0))
                                                .text_color(pal.text_secondary)
                                                .child(SharedString::from(format!(
                                                    "{}",
                                                    p.display()
                                                )))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _ev, _w, cx| {
                                                        if let Some(parent) = p.parent() {
                                                            this.model
                                                                .active_pane_mut()
                                                                .pending_cursor_name =
                                                                Some(name.clone());
                                                            this.navigate_pane(
                                                                this.model.active,
                                                                VfsPath::Local(
                                                                    parent.to_path_buf(),
                                                                ),
                                                            );
                                                        }
                                                        this.modal = ActiveModal::None;
                                                        cx.notify();
                                                    }),
                                                )
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .gap(px(6.0))
                                    .child(menu_item(
                                        "srch-run",
                                        t(locale, TextKey::BtnSearch),
                                        pal,
                                        cx.listener(move |this, _ev, _w, cx| {
                                            this.run_global_search(
                                                query.clone(),
                                                content_query.clone(),
                                            );
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "srch-feed",
                                        t(locale, TextKey::FeedToListbox),
                                        pal,
                                        cx.listener(|this, _ev, _w, cx| {
                                            this.feed_search_to_panel();
                                            cx.notify();
                                        }),
                                    ))
                                    .child(menu_item(
                                        "srch-close",
                                        t(locale, TextKey::Cancel),
                                        pal,
                                        cx.listener(|this, _ev, _w, cx| {
                                            this.modal = ActiveModal::None;
                                            cx.notify();
                                        }),
                                    )),
                            ),
                    ),
            ),
        }
    }
}

fn menu_item(
    id: &'static str,
    label: &'static str,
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
        .text_size(px(12.0))
        .text_color(pal.text_primary)
        .child(label)
        .on_mouse_down(MouseButton::Left, handler)
}

fn toolbar_btn(
    id: &'static str,
    label: &'static str,
    active: bool,
    pal: Palette,
    handler: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(7.0))
        .py(px(3.0))
        .rounded(px(4.0))
        .bg(if active {
            pal.bg_button_active
        } else {
            pal.bg_button
        })
        .hover(|s| s.bg(pal.bg_button_hover))
        .cursor_pointer()
        .text_size(px(11.0))
        .text_color(pal.text_primary)
        .child(label)
        .on_mouse_down(MouseButton::Left, handler)
}

impl Render for RustCommanderWorkspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.drain_messages();
        let pal = Palette::for_mode(self.config.theme);
        let locale = self.config.locale;

        let mut drives_row = div().flex().flex_row().items_center().gap(px(4.0));
        for (i, d) in self.drives.clone().into_iter().enumerate() {
            let p = d.path.clone();
            drives_row = drives_row.child(
                div()
                    .id(SharedString::from(format!("drv-{i}")))
                    .px(px(7.0))
                    .py(px(3.0))
                    .rounded(px(4.0))
                    .bg(pal.bg_button)
                    .hover(|s| s.bg(pal.bg_button_hover))
                    .cursor_pointer()
                    .text_size(px(11.0))
                    .text_color(pal.text_primary)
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
            .h(px(30.0))
            .px(px(8.0))
            .gap(px(4.0))
            .bg(pal.bg_header)
            .border_b_1()
            .border_color(pal.border)
            .child(toolbar_btn(
                "act-side",
                t(locale, TextKey::BtnSidebar),
                show_sidebar,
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
                false,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.modal = ActiveModal::Hotlist;
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-search",
                t(locale, TextKey::BtnSearch),
                false,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.open_global_search();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-hidden",
                t(locale, TextKey::BtnToggleHidden),
                show_hidden,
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
                ext_separate,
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
                name_only,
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
                false,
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
                false,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.config.theme = match this.config.theme {
                        ThemeMode::Dark => ThemeMode::Light,
                        ThemeMode::Light => ThemeMode::Dark,
                    };
                    this.persist_state();
                    cx.notify();
                }),
            ))
            .child(toolbar_btn(
                "act-lang",
                t(locale, TextKey::BtnLang),
                false,
                pal,
                cx.listener(|this, _ev, _w, cx| {
                    this.config.locale = match this.config.locale {
                        Locale::ZhCn => Locale::EnUs,
                        Locale::EnUs => Locale::ZhCn,
                    };
                    this.persist_state();
                    cx.notify();
                }),
            ));

        let drive_bar = div()
            .flex()
            .flex_row()
            .items_center()
            .justify_start()
            .w_full()
            .h(px(26.0))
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
            .h(px(26.0))
            .px(px(10.0))
            .bg(pal.bg_header)
            .border_t_1()
            .border_color(pal.border)
            .text_size(px(11.0))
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
            .bg(pal.bg_window)
            .on_modifiers_changed(
                cx.listener(|this, ev: &gpui::ModifiersChangedEvent, _w, _cx| {
                    this.active_modifiers = ev.modifiers;
                }),
            )
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _w, cx| {
                this.active_modifiers = ev.keystroke.modifiers;
                if this.handle_modal_key(ev, cx) {
                    cx.notify();
                    return;
                }
                let key = ev.keystroke.key.as_str();
                let m = &ev.keystroke.modifiers;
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
                        this.open_rename_modal(pane, &entry);
                    }
                } else if key == "f4" && m.shift {
                    this.open_new_item_modal(pane, false);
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
                    this.open_new_item_modal(pane, true);
                } else if key == "delete" {
                    this.delete_selected(m.shift);
                } else if key == "escape" {
                    this.model.pane_mut(pane).set_quick_filter(String::new());
                    this.model.pane_mut(pane).clear_selection();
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
                    this.open_address_bar(pane);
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
                } else if m.control && key == "f" && m.shift {
                    this.open_global_search();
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
