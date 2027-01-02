//! Pure state transitions. No I/O, no UI toolkit imports.
//! Every function returns the `Vec<Effect>` that `app.rs` / `services/` executes.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rc_core::{
    detect_archive_format, hits_to_virtual_entries, rename_stem_range, resolve_drop_intent, t,
    AppConfig, ColumnKind, ConflictChoice, ConflictDecision, DragButton, DragModifiers, DropIntent,
    DropTargetKind, FolderSizeStats, Locale, PaneId, QuickJumpScope, SearchEvent, SearchQuery,
    SortDirection, SortField, TabCloseResult, TabId, TextKey, ThemeMode, TransferKind,
    TransferStatus,
};
use rc_platform::{ClipboardOp, DriveKind};
use rc_vfs::{paths_equal, same_parent, EntryKind, FileEntry, FileFlags, VfsPath};

use super::event::TransferEventMsg;
use super::gesture::{
    is_valid_paths_drop, DropTarget, GestureState, Point2, DRAG_THRESHOLD_PX,
    RIGHT_DRAG_THRESHOLD_PX,
};
use super::modal::{ModalState, SettingsDraft};
use super::selection::{apply_marquee, apply_row_click, marquee_row_range};
use super::transfer::{ActiveArchiveState, ActiveTransferState, PendingConflict, QueuedTransfer};
use super::{
    expand_address_input, localized_tab_title, validate_item_name, AppState, BackendEvent, Effect,
    ModalFocusTarget, ModalKey, QuickJumpAction, ToastState, UiAction, UiEffect, WorkerKey,
};

pub const TOAST_DURATION_MS: u64 = 3200;

/// Effects to run right after boot.
pub fn boot(state: &mut AppState) -> Vec<Effect> {
    let mut effects = vec![
        reload(state, PaneId::Left),
        reload(state, PaneId::Right),
        Effect::LoadDrives,
        Effect::CheckDefaultFm,
    ];
    let watched = state.watched_dirs();
    if !watched.is_empty() {
        effects.push(Effect::WatchDirs(watched));
    }
    effects
}

pub fn reduce(state: &mut AppState, action: UiAction) -> Vec<Effect> {
    let active = state.model.active;
    let is_drives = matches!(state.pane(active).current_path(), VfsPath::Drives);

    match action {
        UiAction::Noop => vec![],

        // ---- Pane focus & navigation -----------------------------------------------
        UiAction::ActivatePane(pane) => {
            state.model.active = pane;
            vec![]
        }
        UiAction::SwitchActivePane => {
            state.model.switch_active();
            vec![]
        }
        UiAction::SwapPanes => {
            state.model.swap_panes();
            state.generations.pane.swap();
            std::mem::swap(&mut state.last_loaded_path.0, &mut state.last_loaded_path.1);
            std::mem::swap(
                &mut state.pending_select_cursor.0,
                &mut state.pending_select_cursor.1,
            );
            std::mem::swap(
                &mut state.quick_filter_open.0,
                &mut state.quick_filter_open.1,
            );
            let mut effects = vec![Effect::Ui(UiEffect::SwapViewports)];
            push_watch_and_persist(state, &mut effects);
            effects
        }
        UiAction::SyncOppositeToActive => {
            let cur = state.pane(active).current_path().clone();
            navigate_pane(state, active.opposite(), cur)
        }
        UiAction::OpenDirInLeftFromRightCursor => {
            if let Some(entry) = state.pane(PaneId::Right).cursor_entry().cloned() {
                if entry.is_dir() {
                    let prev_active = state.model.active;
                    let effects = navigate_pane(state, PaneId::Left, VfsPath::Local(entry.path));
                    state.model.active = prev_active;
                    return effects;
                }
            }
            vec![]
        }
        UiAction::OpenDirInRightFromLeftCursor => {
            if let Some(entry) = state.pane(PaneId::Left).cursor_entry().cloned() {
                if entry.is_dir() {
                    let prev_active = state.model.active;
                    let effects = navigate_pane(state, PaneId::Right, VfsPath::Local(entry.path));
                    state.model.active = prev_active;
                    return effects;
                }
            }
            vec![]
        }
        UiAction::NavigatePane { pane, path } => navigate_pane(state, pane, path),
        UiAction::GoUp(pane) => {
            state.model.active = pane;
            match state.pane_mut(pane).navigate_up_with_restore() {
                Some(_) => {
                    let mut effects = vec![reload(state, pane)];
                    push_watch_and_persist(state, &mut effects);
                    effects
                }
                None => vec![],
            }
        }
        UiAction::GoBack(pane) => {
            state.model.active = pane;
            if state.pane_mut(pane).tabs.go_back().is_some() {
                reset_pane_selection(state, pane);
                state.pane_mut(pane).cursor_index = 0;
                state.pane_mut(pane).rebuild_visible_indices();
                let has_qf = !state.pane(pane).quick_filter().is_empty();
                state.set_quick_filter_open(pane, has_qf);
                let mut effects =
                    vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::GoForward(pane) => {
            state.model.active = pane;
            if state.pane_mut(pane).tabs.go_forward().is_some() {
                reset_pane_selection(state, pane);
                state.pane_mut(pane).cursor_index = 0;
                state.pane_mut(pane).rebuild_visible_indices();
                let has_qf = !state.pane(pane).quick_filter().is_empty();
                state.set_quick_filter_open(pane, has_qf);
                let mut effects =
                    vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::Refresh(pane) => {
            state.pane_mut(pane).folder_sizes.clear();
            vec![reload(state, pane)]
        }
        UiAction::RefreshAll => {
            state.model.left.folder_sizes.clear();
            state.model.right.folder_sizes.clear();
            vec![
                reload(state, PaneId::Left),
                reload(state, PaneId::Right),
                Effect::LoadDrives,
            ]
        }
        UiAction::MoveCursor { delta, shift } => {
            if shift && !is_drives {
                state.pane_mut(active).shift_move_cursor(delta);
            } else {
                let p = state.pane_mut(active);
                p.move_cursor(delta);
                p.selection_anchor = Some(p.cursor_index);
            }
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::CursorToStart { shift } => {
            if shift && !is_drives {
                state.pane_mut(active).select_range_to(0, false);
            } else {
                let p = state.pane_mut(active);
                p.cursor_index = 0;
                p.selection_anchor = Some(0);
            }
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::CursorToEnd { shift } => {
            let last = state.pane(active).visible_len().saturating_sub(1);
            if shift && !is_drives {
                state.pane_mut(active).select_range_to(last, false);
            } else {
                let p = state.pane_mut(active);
                p.cursor_index = last;
                p.selection_anchor = Some(last);
            }
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::SetCursor { pane, index } => {
            state.model.active = pane;
            let p = state.pane_mut(pane);
            if index < p.visible_len() {
                p.cursor_index = index;
                p.selection_anchor = Some(index);
            }
            vec![]
        }
        UiAction::RowClicked {
            pane,
            index,
            ctrl,
            shift,
        } => {
            state.model.active = pane;
            let on_drives = matches!(state.pane(pane).current_path(), VfsPath::Drives);
            let p = state.pane_mut(pane);
            apply_row_click(p, index, ctrl && !on_drives, shift && !on_drives);
            vec![]
        }
        UiAction::RowDoubleClicked { pane, index } => {
            state.model.active = pane;
            open_index(state, pane, index)
        }
        UiAction::OpenCursor => open_index(state, active, state.pane(active).cursor_index),
        UiAction::OpenEntry { pane, index } => {
            state.model.active = pane;
            open_index(state, pane, index)
        }
        UiAction::OpenSelectedWithSystem(pane) => {
            if let Some(entry) = state.pane(pane).cursor_entry() {
                vec![Effect::OpenWithSystem(entry.path.clone())]
            } else {
                vec![]
            }
        }
        UiAction::OpenTerminalAt(pane) => {
            let dir = state
                .pane(pane)
                .current_path()
                .as_local()
                .map(PathBuf::from)
                .unwrap_or_else(super::default_start_dir);
            vec![Effect::OpenTerminal(dir)]
        }
        UiAction::RevealInSystem(path) => vec![Effect::RevealInSystem(path)],
        UiAction::OpenUrl(url) => vec![Effect::OpenUrl(url)],

        // ---- Quick filter & sort / view options ------------------------------------
        UiAction::SetQuickFilter { pane, query } => {
            state.model.active = pane;
            state.pane_mut(pane).set_quick_filter(query);
            vec![]
        }
        UiAction::AppendQuickFilterChar(ch) => {
            if ch.is_control() {
                return vec![];
            }
            let mut q = state.pane(active).quick_filter().to_string();
            q.push(ch);
            state.pane_mut(active).set_quick_filter(q);
            vec![]
        }
        UiAction::PopQuickFilterChar => {
            let mut q = state.pane(active).quick_filter().to_string();
            if q.pop().is_some() {
                state.pane_mut(active).set_quick_filter(q);
                vec![]
            } else if state.is_quick_filter_visible(active) {
                state.set_quick_filter_open(active, false);
                vec![Effect::Ui(UiEffect::Focus(ModalFocusTarget::MainWindow))]
            } else {
                reduce(state, UiAction::GoUp(active))
            }
        }
        UiAction::ClearQuickFilter(pane) => {
            state.pane_mut(pane).clear_quick_filter();
            state.set_quick_filter_open(pane, false);
            vec![Effect::Ui(UiEffect::Focus(ModalFocusTarget::MainWindow))]
        }
        UiAction::FocusQuickFilter => {
            state.set_quick_filter_open(active, true);
            vec![Effect::Ui(UiEffect::Focus(
                ModalFocusTarget::QuickFilterInput,
            ))]
        }
        UiAction::SortBy { pane, field } => {
            state.model.active = pane;
            let locale = state.config.locale;
            let dirs_first = state.config.dirs_first;
            let p = state.pane_mut(pane);
            let mut spec = p.sort_spec;
            if spec.field == field {
                spec.direction = match spec.direction {
                    SortDirection::Asc => SortDirection::Desc,
                    SortDirection::Desc => SortDirection::Asc,
                };
            } else {
                spec.field = field;
                spec.direction = if matches!(
                    field,
                    SortField::Size
                        | SortField::Modified
                        | SortField::Created
                        | SortField::Accessed
                ) {
                    SortDirection::Desc
                } else {
                    SortDirection::Asc
                };
            }
            spec.dirs_first = dirs_first;
            p.resort_with_locale(spec, locale);
            if matches!(p.current_path(), VfsPath::Drives) {
                sort_drives_entries(state, pane);
            }
            vec![]
        }
        UiAction::ToggleHidden => {
            let show = !state.config.show_hidden;
            state.config.show_hidden = show;
            state.model.left.show_hidden = show;
            state.model.right.show_hidden = show;
            let mut effects = vec![reload(state, PaneId::Left), reload(state, PaneId::Right)];
            push_persist(state, &mut effects);
            effects
        }
        UiAction::CycleSplitLayout => {
            state.model.cycle_split();
            state.config.split_layout = state.model.split;
            persist_only(state)
        }
        UiAction::SetSplitLayout(layout) => {
            state.model.split = layout;
            state.config.split_layout = layout;
            persist_only(state)
        }
        UiAction::ToggleSidebar => {
            state.config.show_sidebar = !state.config.show_sidebar;
            persist_only(state)
        }
        UiAction::ToggleHitTestMode => {
            state.config.hit_test_mode = match state.config.hit_test_mode {
                rc_core::HitTestMode::FullRow => rc_core::HitTestMode::NameOnly,
                rc_core::HitTestMode::NameOnly => rc_core::HitTestMode::FullRow,
            };
            persist_only(state)
        }
        UiAction::ToggleExtensionMode => {
            let next = match state.config.ext_column_mode {
                rc_core::ExtensionColumnMode::Separate => rc_core::ExtensionColumnMode::Combined,
                rc_core::ExtensionColumnMode::Combined => rc_core::ExtensionColumnMode::Separate,
            };
            // The mode and the column lists of both panes must stay in sync,
            // otherwise the header and the column list disagree.
            state.config.set_ext_column_mode(next);
            persist_only(state)
        }
        UiAction::ToggleTheme => {
            state.config.theme = match state.config.theme {
                ThemeMode::Dark => ThemeMode::Light,
                ThemeMode::Light => ThemeMode::Dark,
            };
            persist_only(state)
        }
        UiAction::ToggleLocale => {
            state.config.locale = match state.config.locale {
                Locale::ZhCn => Locale::EnUs,
                Locale::EnUs => Locale::ZhCn,
            };
            let loc = state.config.locale;
            let lspec = state.model.left.sort_spec;
            let rspec = state.model.right.sort_spec;
            state.model.left.resort_with_locale(lspec, loc);
            state.model.right.resort_with_locale(rspec, loc);
            persist_only(state)
        }
        UiAction::SetColumnVisible { pane, col, visible } => {
            if col == ColumnKind::Extension {
                // The extension column is a global feature: it is either shown
                // as its own column in both panes or folded into the name
                // column.
                state.config.set_ext_column_visible(visible);
            } else {
                state
                    .config
                    .columns_mut(pane)
                    .set_column_visible(col, visible);
            }
            persist_only(state)
        }
        UiAction::MoveColumn {
            pane,
            col,
            target_slot,
        } => {
            if state.config.columns_mut(pane).move_column(col, target_slot) {
                persist_only(state)
            } else {
                vec![]
            }
        }
        UiAction::ResizeColumn { pane, col, width } => {
            state.config.columns_mut(pane).set_column_width(col, width);
            persist_only(state)
        }
        UiAction::SetSplitRatio(ratio) => {
            if ratio.is_finite() {
                state.config.split_ratio = ratio.clamp(0.2, 0.8);
            }
            persist_only(state)
        }

        // ---- Selection -------------------------------------------------------------
        UiAction::ToggleSelectAndAdvance => {
            if is_drives {
                return vec![];
            }
            state.pane_mut(active).toggle_select_and_advance();
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::SelectAll => {
            if !is_drives {
                state.pane_mut(active).select_all();
            }
            vec![]
        }
        UiAction::ClearSelection => {
            state.pane_mut(active).clear_selection();
            vec![]
        }

        // ---- Tabs ------------------------------------------------------------------
        UiAction::NewTab(pane) => {
            state.model.active = pane;
            let p = state.pane(pane).current_path().clone();
            open_tab_at(state, pane, p)
        }
        UiAction::NewTabAt { pane, path } => open_tab_at(state, pane, path),
        UiAction::SelectTab { pane, index } => {
            state.model.active = pane;
            if state.pane_mut(pane).tabs.click_tab_header(index) {
                reset_pane_selection(state, pane);
                state.pane_mut(pane).cursor_index = 0;
                state.pane_mut(pane).rebuild_visible_indices();
                let has_qf = !state.pane(pane).quick_filter().is_empty();
                state.set_quick_filter_open(pane, has_qf);
                let mut effects =
                    vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::CycleTab { delta } => {
            if state.pane_mut(active).tabs.cycle_tab(delta) {
                reset_pane_selection(state, active);
                state.pane_mut(active).cursor_index = 0;
                state.pane_mut(active).rebuild_visible_indices();
                let has_qf = !state.pane(active).quick_filter().is_empty();
                state.set_quick_filter_open(active, has_qf);
                let mut effects = vec![
                    reload(state, active),
                    Effect::Ui(UiEffect::ScrollToTop(active)),
                ];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::RequestCloseTab { pane, index } => {
            let maybe_tab = state.pane(pane).tabs.tabs().get(index);
            let is_locked = maybe_tab.is_some_and(|t| t.lock_mode.is_locked());
            if is_locked && state.pane(pane).tabs.tabs().len() > 1 {
                if let Some(tab) = maybe_tab {
                    let tab_id = tab.id;
                    let title = localized_tab_title(tab, state.config.locale);
                    return open_modal(
                        state,
                        ModalState::ConfirmCloseLockedTab {
                            pane,
                            tab_id,
                            title,
                        },
                    );
                }
            }
            match state.pane_mut(pane).tabs.close_tab(index) {
                TabCloseResult::Closed(_) => {
                    state.retain_live_virtual_lists();
                    reset_pane_selection(state, pane);
                    state.pane_mut(pane).cursor_index = 0;
                    state.pane_mut(pane).rebuild_visible_indices();
                    let has_qf = !state.pane(pane).quick_filter().is_empty();
                    state.set_quick_filter_open(pane, has_qf);
                    let mut effects =
                        vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
                    push_watch_and_persist(state, &mut effects);
                    effects
                }
                _ => vec![],
            }
        }
        UiAction::ForceCloseTabById { pane, tab_id } => {
            let mut effects = vec![];
            if let Some(index) = state
                .pane(pane)
                .tabs
                .tabs()
                .iter()
                .position(|t| t.id == tab_id)
            {
                if matches!(
                    state.pane_mut(pane).tabs.force_close_tab(index),
                    TabCloseResult::Closed(_)
                ) {
                    state.retain_live_virtual_lists();
                    reset_pane_selection(state, pane);
                    state.pane_mut(pane).cursor_index = 0;
                    state.pane_mut(pane).rebuild_visible_indices();
                    let has_qf = !state.pane(pane).quick_filter().is_empty();
                    state.set_quick_filter_open(pane, has_qf);
                    effects.push(reload(state, pane));
                    effects.push(Effect::Ui(UiEffect::ScrollToTop(pane)));
                    push_watch_and_persist(state, &mut effects);
                }
            }
            effects.extend(close_modal(state));
            effects
        }
        UiAction::CloseOtherTabs { pane, keep_index } => {
            if state.pane_mut(pane).tabs.close_other_tabs(keep_index) > 0 {
                state.retain_live_virtual_lists();
                reset_pane_selection(state, pane);
                state.pane_mut(pane).cursor_index = 0;
                state.pane_mut(pane).rebuild_visible_indices();
                let has_qf = !state.pane(pane).quick_filter().is_empty();
                state.set_quick_filter_open(pane, has_qf);
                let mut effects =
                    vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::CloseTabsToRight { pane, from_index } => {
            if state.pane_mut(pane).tabs.close_tabs_to_right(from_index) > 0 {
                state.retain_live_virtual_lists();
                reset_pane_selection(state, pane);
                state.pane_mut(pane).cursor_index = 0;
                state.pane_mut(pane).rebuild_visible_indices();
                let has_qf = !state.pane(pane).quick_filter().is_empty();
                state.set_quick_filter_open(pane, has_qf);
                let mut effects =
                    vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::DuplicateTab { pane, index } => {
            if state.pane_mut(pane).tabs.duplicate_tab(index).is_some() {
                reset_pane_selection(state, pane);
                let mut effects = vec![reload(state, pane)];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::ReopenClosedTab(pane) => {
            if state.pane_mut(pane).tabs.reopen_closed_tab().is_some() {
                reset_pane_selection(state, pane);
                let mut effects = vec![reload(state, pane)];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::ResetLockedTab(pane) => {
            let idx = state.pane(pane).tabs.active_index();
            if state.pane_mut(pane).tabs.click_tab_header(idx) {
                reset_pane_selection(state, pane);
                let mut effects = vec![reload(state, pane)];
                push_watch_and_persist(state, &mut effects);
                effects
            } else {
                vec![]
            }
        }
        UiAction::SetTabLockMode { pane, index, mode } => {
            let is_active_tab = index == state.pane(pane).tabs.active_index();
            let old_path = is_active_tab.then(|| state.pane(pane).current_path().clone());
            if let Some(tab_id) = state.pane(pane).tabs.tabs().get(index).map(|t| t.id) {
                if let Some(t) = state.pane_mut(pane).tabs.tab_by_id_mut(tab_id) {
                    t.set_lock_mode(mode);
                }
                let mut effects = vec![];
                if let Some(prev) = old_path {
                    if *state.pane(pane).current_path() != prev {
                        reset_pane_selection(state, pane);
                        effects.push(reload(state, pane));
                        push_watch_and_persist(state, &mut effects);
                        return effects;
                    }
                }
                push_persist(state, &mut effects);
                return effects;
            }
            vec![]
        }
        UiAction::TransferTab {
            source_pane,
            source_index,
            target_pane,
            target_index,
            clone,
        } => transfer_tab_between_panes(
            state,
            source_pane,
            source_index,
            target_pane,
            target_index,
            clone,
        ),
        UiAction::OpenTabAliasModal { pane, tab_id } => {
            let Some(tab) = state.pane(pane).tabs.tab_by_id(tab_id) else {
                return vec![];
            };
            let text = tab.alias.clone().unwrap_or_default();
            let color = tab.color;
            let mut effects = open_modal(
                state,
                ModalState::TabAlias {
                    pane,
                    tab_id,
                    text,
                    color,
                },
            );
            effects.push(Effect::Ui(UiEffect::Focus(
                ModalFocusTarget::ModalTextInput,
            )));
            effects
        }
        UiAction::SetTabAliasText(text) => {
            if let ModalState::TabAlias { text: t_ref, .. } = &mut state.modal {
                *t_ref = text;
            }
            vec![]
        }
        UiAction::SetTabAliasColor(color) => {
            if let ModalState::TabAlias { color: c_ref, .. } = &mut state.modal {
                *c_ref = color;
            }
            vec![]
        }
        UiAction::SubmitTabAlias => {
            if let ModalState::TabAlias {
                pane,
                tab_id,
                text,
                color,
            } = state.modal.clone()
            {
                if let Some(tab) = state.pane_mut(pane).tabs.tab_by_id_mut(tab_id) {
                    let trimmed = text.trim();
                    tab.alias = (!trimmed.is_empty()).then(|| trimmed.to_string());
                    tab.color = color;
                }
                let mut effects = close_modal(state);
                push_persist(state, &mut effects);
                return effects;
            }
            vec![]
        }

        // ---- File operations, transfer & archive -----------------------------------
        UiAction::CopyToOpposite => start_transfer_to_opposite(state, TransferKind::Copy),
        UiAction::MoveToOpposite => start_transfer_to_opposite(state, TransferKind::Move),
        UiAction::StartTransfer {
            kind,
            sources,
            dst_dir,
        } => start_transfer(state, kind, sources, dst_dir),
        UiAction::CancelTransfer => {
            if let Some(active_tx) = &state.transfer.active {
                vec![Effect::CancelWorker(WorkerKey::Transfer(active_tx.job_id))]
            } else {
                vec![]
            }
        }
        UiAction::PauseOrResumeTransfer => {
            // Pause/resume is toggled via TransferControl in App.
            vec![]
        }
        UiAction::ConflictChoose(choice) => {
            if let ModalState::Conflict {
                info,
                respond,
                apply_to_all,
            } = state.modal.clone()
            {
                let job_id = info.job_id;
                let decision = ConflictDecision {
                    choice,
                    apply_to_all,
                };
                if choice == ConflictChoice::Cancel {
                    state
                        .transfer
                        .pending_conflicts
                        .retain(|c| c.info.job_id != job_id);
                }
                let effects = vec![Effect::RespondConflict { respond, decision }];
                if let Some(next) = state.transfer.pending_conflicts.pop_front() {
                    state.modal = ModalState::Conflict {
                        info: next.info,
                        respond: next.respond,
                        apply_to_all: false,
                    };
                } else {
                    state.modal = ModalState::None;
                }
                effects
            } else {
                vec![]
            }
        }
        UiAction::ConflictToggleApplyAll => {
            if let ModalState::Conflict { apply_to_all, .. } = &mut state.modal {
                *apply_to_all = !*apply_to_all;
            }
            vec![]
        }
        UiAction::RequestDelete { permanent } => {
            if is_drives {
                return vec![];
            }
            let paths = state.pane(active).effective_selection();
            request_delete_paths(state, active, paths, permanent)
        }
        UiAction::RequestDeletePaths {
            pane,
            paths,
            permanent,
        } => {
            if matches!(state.pane(pane).current_path(), VfsPath::Drives) {
                return vec![];
            }
            request_delete_paths(state, pane, paths, permanent)
        }
        UiAction::ConfirmDeleteExecute => {
            if let ModalState::ConfirmDelete {
                pane,
                paths,
                permanent,
            } = state.modal.clone()
            {
                let mut effects = close_modal(state);
                effects.push(Effect::DeletePaths {
                    pane,
                    paths,
                    permanent,
                });
                effects
            } else {
                vec![]
            }
        }
        UiAction::ClipboardCopyOrCut(op) => {
            if is_drives {
                return vec![];
            }
            let paths = state.pane(active).effective_selection();
            if paths.is_empty() {
                return vec![];
            }
            // Commit `cut_paths` only after `ClipboardWritten { result: Ok(()) }`.
            state.pending_cut_paths = if op == ClipboardOp::Cut {
                Some(paths.iter().cloned().collect())
            } else {
                Some(std::collections::HashSet::new())
            };
            vec![Effect::CopyToClipboard { paths, op }]
        }
        UiAction::ClipboardPaste => {
            let Some(dst_dir) = state
                .pane(active)
                .current_path()
                .as_local()
                .map(PathBuf::from)
            else {
                return vec![];
            };
            vec![Effect::ReadClipboardAndPaste { dst_dir }]
        }
        UiAction::CopyCurrentPath(pane) => {
            let text = state.pane(pane).current_path().display_path();
            let mut effects = vec![Effect::CopyTextToClipboard(text)];
            effects.extend(show_toast(
                state,
                t(state.config.locale, TextKey::StatusPathCopied).to_string(),
                false,
            ));
            effects
        }
        UiAction::CopySmartPath => {
            let p = state.pane(active);
            let sel = p.explicit_selection_in_order();
            let text = if !sel.is_empty() {
                sel.iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("\n")
            } else if let Some(entry) = p.cursor_entry() {
                entry.path.to_string_lossy().into_owned()
            } else {
                p.current_path().display_path()
            };
            let mut effects = vec![Effect::CopyTextToClipboard(text)];
            effects.extend(show_toast(
                state,
                t(state.config.locale, TextKey::StatusPathCopied).to_string(),
                false,
            ));
            effects
        }
        UiAction::CompressToZip { pane, target } => {
            if state.transfer.active_archive.is_some() {
                return show_toast(
                    state,
                    "Another archive operation is already running".into(),
                    false,
                );
            }
            let sel = state.pane(pane).explicit_selection_in_order();
            let sources = if sel.contains(&target) {
                sel
            } else {
                vec![target.clone()]
            };
            let target_dir = state
                .pane(pane)
                .current_path()
                .as_local()
                .map(PathBuf::from)
                .or_else(|| target.parent().map(Path::to_path_buf))
                .unwrap_or_else(super::default_start_dir);
            let archive_name = drop_name(&target);
            let gen = state.generations.bump_archive();
            state.transfer.active_archive = Some(ActiveArchiveState {
                generation: gen,
                progress: rc_core::ArchiveProgress {
                    is_compress: true,
                    archive_name,
                    current_file: String::new(),
                    bytes_done: 0,
                    bytes_total: 0,
                    files_done: 0,
                    files_total: sources.len(),
                    indeterminate: true,
                },
                target_dir: target_dir.clone(),
            });
            vec![Effect::StartCompressZip {
                generation: gen,
                sources,
                target_dir,
            }]
        }
        UiAction::ExtractArchive {
            archive_path,
            into_subfolder,
        } => {
            if state.transfer.active_archive.is_some() {
                return show_toast(
                    state,
                    "Another archive operation is already running".into(),
                    false,
                );
            }
            let Some(format) = detect_archive_format(&archive_path) else {
                return show_toast(state, "Unsupported archive format".into(), true);
            };
            let refresh_dir = archive_path
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(super::default_start_dir);
            let gen = state.generations.bump_archive();
            state.transfer.active_archive = Some(ActiveArchiveState {
                generation: gen,
                progress: rc_core::ArchiveProgress {
                    is_compress: false,
                    archive_name: drop_name(&archive_path),
                    current_file: String::new(),
                    bytes_done: 0,
                    bytes_total: 0,
                    files_done: 0,
                    files_total: 0,
                    indeterminate: true,
                },
                target_dir: refresh_dir.clone(),
            });
            vec![Effect::StartExtractArchive {
                generation: gen,
                archive_path,
                refresh_dir,
                into_subfolder,
                locale: state.config.locale,
                format,
            }]
        }
        UiAction::CancelArchive => {
            if state.transfer.active_archive.is_some() {
                vec![Effect::CancelWorker(WorkerKey::Archive)]
            } else {
                vec![]
            }
        }

        // ---- Rename / NewItem / AddressBar -----------------------------------------
        UiAction::OpenRenameModal(pane) => {
            if matches!(state.pane(pane).current_path(), VfsPath::Drives) {
                return vec![];
            }
            let Some(entry) = state.pane(pane).cursor_entry().cloned() else {
                return vec![];
            };
            let is_dir = entry.is_dir();
            open_rename_modal(state, pane, entry.path, is_dir)
        }
        UiAction::OpenRenameModalFor {
            pane,
            target,
            is_dir,
        } => {
            if matches!(state.pane(pane).current_path(), VfsPath::Drives) {
                return vec![];
            }
            open_rename_modal(state, pane, target, is_dir)
        }
        UiAction::ToggleRenameStemSelection => {
            if let ModalState::Rename {
                is_dir,
                text,
                stem_selected,
                ..
            } = &mut state.modal
            {
                let next = !*stem_selected;
                *stem_selected = next;
                let (start, end) = if next {
                    let r = rename_stem_range(text, *is_dir);
                    (r.start, r.end)
                } else {
                    (0, text.len())
                };
                return vec![Effect::Ui(UiEffect::SelectRange {
                    target: ModalFocusTarget::ModalTextInput,
                    start,
                    end,
                })];
            }
            vec![]
        }
        UiAction::OpenNewItemModal { pane, is_dir } => {
            if state.pane(pane).current_path().as_local().is_none() {
                return vec![];
            }
            let mut effects = open_modal(
                state,
                ModalState::NewItem {
                    pane,
                    is_dir,
                    text: String::new(),
                    error: None,
                },
            );
            effects.push(Effect::Ui(UiEffect::Focus(
                ModalFocusTarget::ModalTextInput,
            )));
            effects
        }
        UiAction::OpenAddressBar(pane) => {
            let text = state.pane(pane).current_path().display_path();
            let mut effects = open_modal(
                state,
                ModalState::AddressBar {
                    pane,
                    text,
                    error: None,
                },
            );
            effects.push(Effect::Ui(UiEffect::Focus(
                ModalFocusTarget::ModalTextInput,
            )));
            effects
        }
        UiAction::SetModalText(text) => {
            match &mut state.modal {
                ModalState::Rename { text: t, error, .. }
                | ModalState::NewItem { text: t, error, .. }
                | ModalState::AddressBar { text: t, error, .. } => {
                    *t = text;
                    *error = None;
                }
                ModalState::TabAlias { text: t, .. } => *t = text,
                _ => {}
            }
            vec![]
        }
        UiAction::SubmitModal => submit_modal(state),

        // ---- Hotlist ---------------------------------------------------------------
        UiAction::OpenHotlist => {
            let label = state.pane(active).current_path().display_name();
            open_modal(state, ModalState::Hotlist { new_label: label })
        }
        UiAction::SetHotlistNewLabel(label) => {
            if let ModalState::Hotlist { new_label } = &mut state.modal {
                *new_label = label;
            }
            vec![]
        }
        UiAction::AddCurrentToHotlist(pane) => {
            let Some(local) = state
                .pane(pane)
                .current_path()
                .as_local()
                .map(PathBuf::from)
            else {
                return vec![];
            };
            let title = local
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| local.to_string_lossy().into_owned());
            state.hotlist.add(title, local);
            let mut effects = show_toast(
                state,
                t(state.config.locale, TextKey::StatusHotlistAdded).to_string(),
                false,
            );
            push_persist(state, &mut effects);
            effects
        }
        UiAction::AddHotlistItem { label, path } => {
            let title = if label.trim().is_empty() {
                drop_name(&path)
            } else {
                label.trim().to_string()
            };
            state.hotlist.add(title, path);
            let mut effects = show_toast(
                state,
                t(state.config.locale, TextKey::StatusHotlistAdded).to_string(),
                false,
            );
            push_persist(state, &mut effects);
            effects
        }
        UiAction::RemoveHotlistItem(idx) => {
            state.hotlist.remove(idx);
            persist_only(state)
        }
        UiAction::JumpHotlistItem(idx) => {
            let Some(item) = state.hotlist.items.get(idx).cloned() else {
                return vec![];
            };
            let mut effects = close_modal(state);
            effects.extend(navigate_pane(state, active, VfsPath::Local(item.path)));
            effects
        }

        // ---- Search ----------------------------------------------------------------
        UiAction::OpenSearch => {
            let root = state
                .pane(active)
                .current_path()
                .as_local()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| super::default_start_dir().to_string_lossy().into_owned());
            let mut effects = open_modal(
                state,
                ModalState::Search {
                    root,
                    name_query: String::new(),
                    content_query: String::new(),
                    hits: Vec::new(),
                    searching: false,
                    scanned: 0,
                    matched: 0,
                    case_sensitive: false,
                    use_regex: false,
                    include_subdirs: true,
                    engine: None,
                    error: None,
                    selected_idx: 0,
                },
            );
            effects.push(Effect::Ui(UiEffect::Focus(
                ModalFocusTarget::SearchNameInput,
            )));
            effects
        }
        UiAction::SetSearchRoot(v) => {
            if let ModalState::Search { root, .. } = &mut state.modal {
                *root = v;
            }
            vec![]
        }
        UiAction::SetSearchName(v) => {
            if let ModalState::Search { name_query, .. } = &mut state.modal {
                *name_query = v;
            }
            vec![]
        }
        UiAction::SetSearchContent(v) => {
            if let ModalState::Search { content_query, .. } = &mut state.modal {
                *content_query = v;
            }
            vec![]
        }
        UiAction::ToggleSearchCaseSensitive => {
            if let ModalState::Search { case_sensitive, .. } = &mut state.modal {
                *case_sensitive = !*case_sensitive;
            }
            vec![]
        }
        UiAction::ToggleSearchRegex => {
            if let ModalState::Search { use_regex, .. } = &mut state.modal {
                *use_regex = !*use_regex;
            }
            vec![]
        }
        UiAction::ToggleSearchIncludeSubdirs => {
            if let ModalState::Search {
                include_subdirs, ..
            } = &mut state.modal
            {
                *include_subdirs = !*include_subdirs;
            }
            vec![]
        }
        UiAction::StartSearch => start_search(state),
        UiAction::StopSearch => {
            state.generations.bump_search();
            if let ModalState::Search { searching, .. } = &mut state.modal {
                *searching = false;
            }
            vec![Effect::CancelWorker(WorkerKey::Search)]
        }
        UiAction::SelectSearchHit(idx) => {
            if let ModalState::Search {
                hits, selected_idx, ..
            } = &mut state.modal
            {
                if idx < hits.len() {
                    *selected_idx = idx;
                }
            }
            vec![]
        }
        UiAction::OpenSearchHit(idx) => {
            let hit = match &state.modal {
                ModalState::Search { hits, .. } => hits.get(idx).cloned(),
                _ => None,
            };
            let Some(hit) = hit else {
                return vec![];
            };
            let target_dir = if hit.entry.is_dir() {
                hit.entry.path.clone()
            } else {
                hit.entry
                    .path
                    .parent()
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| hit.entry.path.clone())
            };
            let mut effects = close_modal(state);
            if !hit.entry.is_dir() {
                state.pane_mut(active).pending_cursor_name = Some(hit.entry.name.clone());
            }
            effects.extend(navigate_pane(state, active, VfsPath::Local(target_dir)));
            effects
        }
        UiAction::FeedSearchToPanel => {
            let ModalState::Search {
                hits, name_query, ..
            } = state.modal.clone()
            else {
                return vec![];
            };
            if hits.is_empty() {
                return vec![];
            }
            let title = if name_query.trim().is_empty() {
                "Search Results".to_string()
            } else {
                format!("Search: {}", name_query.trim())
            };
            let entries = hits_to_virtual_entries(hits);
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let id = format!("search-{}-{nanos}", state.generations.search);
            state.virtual_lists.insert(id.clone(), entries);
            let vfs_path = VfsPath::VirtualList { id, title };
            let mut effects = close_modal(state);
            effects.extend(open_tab_at(state, active, vfs_path));
            effects
        }

        // ---- QuickJump -------------------------------------------------------------
        UiAction::OpenQuickJump => {
            let mut effects = open_modal(
                state,
                ModalState::QuickJump {
                    query: String::new(),
                    scope: QuickJumpScope::AllDrives,
                    hits: Vec::new(),
                    selected_idx: 0,
                    searching: false,
                    engine: None,
                    action_menu_open: false,
                    action_idx: 0,
                },
            );
            effects.push(Effect::Ui(UiEffect::Focus(
                ModalFocusTarget::QuickJumpInput,
            )));
            effects
        }
        UiAction::SetQuickJumpQuery(query) => {
            let scope = match &mut state.modal {
                ModalState::QuickJump {
                    query: q,
                    scope,
                    selected_idx,
                    action_menu_open,
                    searching,
                    ..
                } => {
                    *q = query.clone();
                    *selected_idx = 0;
                    *action_menu_open = false;
                    *searching = !query.trim().is_empty();
                    *scope
                }
                _ => return vec![],
            };
            if query.trim().is_empty() {
                state.generations.bump_quick_jump();
                if let ModalState::QuickJump {
                    hits, searching, ..
                } = &mut state.modal
                {
                    hits.clear();
                    *searching = false;
                }
                return vec![Effect::CancelWorker(WorkerKey::QuickJump)];
            }
            launch_quick_jump(state, query, scope)
        }
        UiAction::SetQuickJumpScope(scope) => {
            let query = match &mut state.modal {
                ModalState::QuickJump {
                    scope: s,
                    query,
                    selected_idx,
                    searching,
                    ..
                } => {
                    *s = scope;
                    *selected_idx = 0;
                    *searching = !query.trim().is_empty();
                    query.clone()
                }
                _ => return vec![],
            };
            if query.trim().is_empty() {
                vec![]
            } else {
                launch_quick_jump(state, query, scope)
            }
        }
        UiAction::SelectQuickJumpHit(idx) => {
            if let ModalState::QuickJump {
                hits, selected_idx, ..
            } = &mut state.modal
            {
                if idx < hits.len() {
                    *selected_idx = idx;
                }
            }
            vec![]
        }
        UiAction::ToggleQuickJumpActionMenu => {
            if let ModalState::QuickJump {
                action_menu_open,
                action_idx,
                hits,
                ..
            } = &mut state.modal
            {
                if !hits.is_empty() {
                    *action_menu_open = !*action_menu_open;
                    *action_idx = 0;
                }
            }
            vec![]
        }
        UiAction::SelectQuickJumpAction(idx) => {
            if let ModalState::QuickJump { action_idx, .. } = &mut state.modal {
                *action_idx = idx.min(6);
            }
            vec![]
        }
        UiAction::ExecuteQuickJumpAction { hit_index, action } => {
            execute_quick_jump_action(state, hit_index, action)
        }

        // ---- FolderSize / Properties / About / Settings ----------------------------
        UiAction::OpenFolderSize { pane, targets } => {
            let (target_list, display_label) = match targets {
                Some(list) if !list.is_empty() => {
                    let label = if list.len() == 1 {
                        drop_name(&list[0])
                    } else {
                        format!("{} items", list.len())
                    };
                    (list, label)
                }
                _ => {
                    let sel = state.pane(pane).explicit_selection_in_order();
                    if !sel.is_empty() {
                        let label = if sel.len() == 1 {
                            drop_name(&sel[0])
                        } else {
                            format!("{} items", sel.len())
                        };
                        (sel, label)
                    } else if let Some(local) = state.pane(pane).current_path().as_local() {
                        let p = local.to_path_buf();
                        let label = drop_name(&p);
                        (vec![p], label)
                    } else {
                        return vec![];
                    }
                }
            };
            let gen = state.generations.bump_folder_size();
            let mut effects = open_modal(
                state,
                ModalState::FolderSize {
                    targets: target_list.clone(),
                    display_label,
                    stats: FolderSizeStats::default(),
                    calculating: true,
                    cancelled: false,
                },
            );
            effects.push(Effect::StartFolderSize {
                generation: gen,
                targets: target_list,
            });
            effects
        }
        UiAction::CancelFolderSize => {
            state.generations.bump_folder_size();
            if let ModalState::FolderSize {
                calculating,
                cancelled,
                ..
            } = &mut state.modal
            {
                *calculating = false;
                *cancelled = true;
            }
            vec![Effect::CancelWorker(WorkerKey::FolderSize)]
        }
        UiAction::OpenProperties { pane, path } => {
            let entry = state
                .pane(pane)
                .entries
                .iter()
                .find(|e| e.path == path)
                .cloned()
                .unwrap_or_else(|| FileEntry {
                    name: drop_name(&path),
                    stem: drop_name(&path),
                    extension: path
                        .extension()
                        .map(|e| e.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                    path: path.clone(),
                    kind: if path.is_dir() {
                        EntryKind::Dir
                    } else {
                        EntryKind::File
                    },
                    size: 0,
                    modified: None,
                    created: None,
                    accessed: None,
                    unix_mode: None,
                    flags: FileFlags::empty(),
                });
            let is_dir = entry.is_dir();
            let cached = state.pane(pane).folder_sizes.get(&path).copied();
            let measuring = is_dir && cached.is_none();
            let mut effects = open_modal(
                state,
                ModalState::Properties {
                    path: path.clone(),
                    entry,
                    folder_size: cached,
                    measuring,
                },
            );
            if measuring {
                let gen = state.generations.bump_props_measure();
                effects.push(Effect::MeasurePropsFolder {
                    generation: gen,
                    path,
                });
            }
            effects
        }
        UiAction::OpenPropertiesForCursor(pane) => {
            if matches!(state.pane(pane).current_path(), VfsPath::Drives) {
                return vec![];
            }
            let Some(entry) = state.pane(pane).cursor_entry().cloned() else {
                return vec![];
            };
            reduce(
                state,
                UiAction::OpenProperties {
                    pane,
                    path: entry.path,
                },
            )
        }
        UiAction::OpenNativeProperties { pane, paths } => {
            vec![Effect::NativeProperties { pane, paths }]
        }
        UiAction::OpenAbout { tab } => open_modal(state, ModalState::About { active_tab: tab }),
        UiAction::SetAboutTab(tab) => {
            if let ModalState::About { active_tab } = &mut state.modal {
                *active_tab = tab;
            }
            vec![]
        }
        UiAction::OpenSettings => {
            let draft = SettingsDraft {
                active_tab: 0,
                ui_font: state.config.ui_font_family.clone(),
                list_font: state.config.list_font_family.clone(),
                everything_instance: state.config.everything_instance.clone().unwrap_or_default(),
                custom_terminal: state.config.custom_terminal.clone().unwrap_or_default(),
                initial_config: Box::new(state.config.clone()),
            };
            open_modal(state, ModalState::Settings(draft))
        }
        UiAction::SetSettingsTab(tab) => {
            if let ModalState::Settings(d) = &mut state.modal {
                d.active_tab = tab;
            }
            vec![]
        }
        UiAction::SetSettingsUiFont(v) => {
            if let ModalState::Settings(d) = &mut state.modal {
                d.ui_font = v.clone();
            }
            state.config.ui_font_family = v.trim().to_string();
            vec![]
        }
        UiAction::SetSettingsUiFontSize(v) => {
            if v.is_finite() {
                state.config.ui_font_size = v.clamp(10.0, 20.0);
            }
            vec![]
        }
        UiAction::SetSettingsListFont(v) => {
            if let ModalState::Settings(d) = &mut state.modal {
                d.list_font = v.clone();
            }
            state.config.list_font_family = v.trim().to_string();
            vec![]
        }
        UiAction::SetSettingsListFontSize(v) => {
            if v.is_finite() {
                state.config.list_font_size = v.clamp(10.0, 24.0);
            }
            vec![]
        }
        UiAction::SetSettingsRowHeight(v) => {
            if v.is_finite() {
                state.config.row_height = v.clamp(18.0, 48.0);
            }
            vec![]
        }
        UiAction::SetSettingsTheme(t_mode) => {
            state.config.theme = t_mode;
            vec![]
        }
        UiAction::SetSettingsLocale(locale) => {
            state.config.locale = locale;
            let lspec = state.model.left.sort_spec;
            let rspec = state.model.right.sort_spec;
            state.model.left.resort_with_locale(lspec, locale);
            state.model.right.resort_with_locale(rspec, locale);
            vec![]
        }
        UiAction::SetSettingsSplitLayout(layout) => {
            state.config.split_layout = layout;
            state.model.split = layout;
            vec![]
        }
        UiAction::SetSettingsHitTestMode(m) => {
            state.config.hit_test_mode = m;
            vec![]
        }
        UiAction::SetSettingsExtMode(m) => {
            state.config.set_ext_column_mode(m);
            vec![]
        }
        UiAction::SetSettingsShowHidden(v) => {
            state.config.show_hidden = v;
            state.model.left.show_hidden = v;
            state.model.right.show_hidden = v;
            vec![reload(state, PaneId::Left), reload(state, PaneId::Right)]
        }
        UiAction::SetSettingsDirsFirst(v) => {
            state.config.dirs_first = v;
            let loc = state.config.locale;
            let mut lspec = state.model.left.sort_spec;
            lspec.dirs_first = v;
            state.model.left.resort_with_locale(lspec, loc);
            let mut rspec = state.model.right.sort_spec;
            rspec.dirs_first = v;
            state.model.right.resort_with_locale(rspec, loc);
            vec![]
        }
        UiAction::SetSettingsShowSidebar(v) => {
            state.config.show_sidebar = v;
            vec![]
        }
        UiAction::SetSettingsConfirmTrashDelete(v) => {
            state.config.confirm_trash_delete = v;
            vec![]
        }
        UiAction::SetSettingsUseNativeIcons(v) => {
            state.config.use_native_icons = v;
            vec![]
        }
        UiAction::SetSettingsTabWidthMode(m) => {
            state.config.tab_width_mode = m;
            vec![]
        }
        UiAction::SetSettingsTabFixedWidth(v) => {
            if v.is_finite() {
                state.config.tab_fixed_width = v.clamp(90.0, 320.0);
            }
            vec![]
        }
        UiAction::SetSettingsTabMultiRow(v) => {
            state.config.tab_multi_row = v;
            vec![]
        }
        UiAction::SetSettingsWindowStartMode(m) => {
            state.config.window_start_mode = m;
            vec![]
        }
        UiAction::SetSettingsEverythingInstance(v) => {
            if let ModalState::Settings(d) = &mut state.modal {
                d.everything_instance = v.clone();
            }
            let trimmed = v.trim();
            state.config.everything_instance = (!trimmed.is_empty()).then(|| trimmed.to_string());
            vec![]
        }
        UiAction::SetSettingsCustomTerminal(v) => {
            if let ModalState::Settings(d) = &mut state.modal {
                d.custom_terminal = v.clone();
            }
            let trimmed = v.trim();
            state.config.custom_terminal = (!trimmed.is_empty()).then(|| trimmed.to_string());
            vec![]
        }
        UiAction::ResetSettingsDefaults => {
            let geo = state.config.window_geometry;
            let next = AppConfig {
                window_geometry: geo,
                ..AppConfig::default()
            };
            state.config = next;
            state.model.split = state.config.split_layout;
            state.model.left.show_hidden = state.config.show_hidden;
            state.model.right.show_hidden = state.config.show_hidden;
            let loc = state.config.locale;
            let mut lspec = state.model.left.sort_spec;
            lspec.dirs_first = state.config.dirs_first;
            state.model.left.resort_with_locale(lspec, loc);
            let mut rspec = state.model.right.sort_spec;
            rspec.dirs_first = state.config.dirs_first;
            state.model.right.resort_with_locale(rspec, loc);
            if let ModalState::Settings(d) = &mut state.modal {
                d.ui_font = state.config.ui_font_family.clone();
                d.list_font = state.config.list_font_family.clone();
                d.everything_instance.clear();
                d.custom_terminal.clear();
            }
            vec![reload(state, PaneId::Left), reload(state, PaneId::Right)]
        }
        UiAction::SettingsCancel => close_modal_inner(state, false),
        UiAction::SettingsSave => close_modal_inner(state, true),
        UiAction::EnableDefaultFm => vec![Effect::EnableDefaultFm],
        UiAction::RestoreDefaultFm => vec![Effect::RestoreDefaultFm],

        // ---- Context menu / SendTo / Native menu -----------------------------------
        UiAction::OpenContextMenu {
            pane,
            kind,
            position,
        } => {
            state.model.active = pane;
            // Right-clicking an unselected item must target ONLY that item (never old selection).
            if let super::modal::ContextMenuKind::Item { target, .. } = &kind {
                let p = state.pane_mut(pane);
                if !p.selected_paths.contains(target) {
                    p.selected_paths.clear();
                    let found_idx = p.visible_entries().position(|e| &e.path == target);
                    if let Some(idx) = found_idx {
                        p.cursor_index = idx;
                        p.selection_anchor = Some(idx);
                    }
                    p.selected_paths.insert(target.clone());
                }
            }
            open_modal(
                state,
                ModalState::ContextMenu {
                    pane,
                    kind,
                    position,
                },
            )
        }
        UiAction::OpenSendToMenu {
            pane,
            paths,
            position,
        } => vec![Effect::OpenSendToMenu {
            pane,
            paths,
            position,
        }],
        UiAction::InvokeSendTo { target, paths } => {
            let mut effects = close_modal(state);
            match target.kind {
                rc_platform::SendToKind::CompressedFolder => {
                    if let Some(first) = paths.first().cloned() {
                        effects.extend(reduce(
                            state,
                            UiAction::CompressToZip {
                                pane: state.model.active,
                                target: first,
                            },
                        ));
                    }
                }
                rc_platform::SendToKind::DocumentsFolder => {
                    if let Some(docs) = rc_platform::user_documents_dir() {
                        effects.extend(start_transfer(state, TransferKind::Copy, paths, docs));
                    } else {
                        effects.extend(show_toast(
                            state,
                            "Documents folder unavailable".into(),
                            true,
                        ));
                    }
                }
                _ => effects.push(Effect::InvokeSendTo { target, paths }),
            }
            effects
        }
        UiAction::OpenSendToFolder => {
            let mut effects = close_modal(state);
            effects.push(Effect::OpenSendToFolder);
            effects
        }
        UiAction::OpenNativeContextMenu {
            pane,
            target,
            bg,
            extended_verbs,
        } => {
            let mut effects = close_modal(state);
            if bg {
                let dir = state
                    .pane(pane)
                    .current_path()
                    .as_local()
                    .map(PathBuf::from);
                if let Some(d) = dir {
                    effects.push(Effect::NativeContextMenu {
                        paths: vec![],
                        bg_dir: Some(d),
                        extended_verbs,
                    });
                }
            } else {
                let paths = match target {
                    Some(p) => {
                        let sel = state.pane(pane).explicit_selection_in_order();
                        if sel.contains(&p) {
                            sel
                        } else {
                            vec![p]
                        }
                    }
                    None => state.pane(pane).effective_selection(),
                };
                if !paths.is_empty() {
                    effects.push(Effect::NativeContextMenu {
                        paths,
                        bg_dir: None,
                        extended_verbs,
                    });
                }
            }
            effects
        }

        // ---- Pointer gestures / DnD / Marquee --------------------------------------
        UiAction::GesturePressRow {
            pane,
            index,
            origin,
            button,
            modifiers,
        } => {
            // Auto-recover from any stuck gesture on a new press.
            state.gesture.reset();
            state.model.active = pane;
            let on_drives = matches!(state.pane(pane).current_path(), VfsPath::Drives);
            if on_drives {
                let p_mut = state.pane_mut(pane);
                if index < p_mut.visible_len() {
                    p_mut.cursor_index = index;
                    p_mut.selection_anchor = Some(index);
                }
                return vec![];
            }
            let p = state.pane(pane);
            let Some(entry) = p.visible_entries().nth(index) else {
                return vec![];
            };
            let sources = if p.selected_paths.contains(&entry.path) {
                p.explicit_selection_in_order()
            } else {
                vec![entry.path.clone()]
            };
            if button == DragButton::Left && !modifiers.shift && !modifiers.ctrl {
                let p_mut = state.pane_mut(pane);
                if !p_mut.selected_paths.contains(&sources[0]) {
                    p_mut.selected_paths.clear();
                    p_mut.cursor_index = index;
                    p_mut.selection_anchor = Some(index);
                }
            }
            state.gesture = GestureState::PressingRow {
                pane,
                index,
                sources,
                origin,
                button,
                modifiers,
            };
            vec![]
        }
        UiAction::GesturePressBlank {
            pane,
            origin,
            origin_content_y,
            modifiers,
        } => {
            state.gesture.reset();
            state.model.active = pane;
            if matches!(state.pane(pane).current_path(), VfsPath::Drives) {
                return vec![];
            }
            let base = state.pane(pane).selected_paths.clone();
            state.gesture = GestureState::PressingBlank {
                pane,
                origin,
                origin_content_y,
                modifiers,
                base_selection: base,
            };
            vec![]
        }
        UiAction::GestureStartTabDrag {
            source_pane,
            source_index,
            origin,
        } => {
            state.gesture.reset();
            let Some(tab) = state.pane(source_pane).tabs.tabs().get(source_index) else {
                return vec![];
            };
            let label = localized_tab_title(tab, state.config.locale);
            state.gesture = GestureState::DraggingTab {
                source_pane,
                source_index,
                label,
                origin,
                current: origin,
                active: false,
                hover_tab: None,
            };
            vec![]
        }
        UiAction::GestureStartSplitResize { origin_x, origin_y } => {
            state.gesture = GestureState::ResizingSplit {
                origin_x,
                origin_y,
                initial_ratio: state.config.split_ratio,
            };
            vec![]
        }
        UiAction::GestureStartColumnResize {
            pane,
            col,
            origin_x,
        } => {
            let initial_width = state.config.columns(pane).column_width(col);
            state.gesture = GestureState::ResizingColumn {
                pane,
                col,
                origin_x,
                initial_width,
            };
            vec![]
        }
        UiAction::GestureStartColumnDrag {
            pane,
            col,
            origin_x,
        } => {
            state.gesture = GestureState::DraggingColumn {
                pane,
                col,
                origin_x,
                current_x: origin_x,
                active: false,
                target_slot: None,
            };
            vec![]
        }
        UiAction::GestureMove {
            position,
            content_y,
            modifiers,
        } => handle_gesture_move(state, position, content_y, modifiers),
        UiAction::GestureHoverDrop { target, modifiers } => {
            if let GestureState::Dragging {
                source_pane,
                sources,
                button,
                hover,
                intent,
                ..
            } = &mut state.gesture
            {
                if let Some(t) = &target {
                    if is_valid_paths_drop(sources, t.dir()) {
                        let target_kind = match t {
                            DropTarget::PaneBlank { .. } => DropTargetKind::EmptyArea,
                            DropTarget::Subfolder { target_dir, .. } => {
                                DropTargetKind::Subfolder(target_dir.clone())
                            }
                            DropTarget::Tab { .. } => DropTargetKind::TabHeader(TabId(0)),
                            DropTarget::Breadcrumb { target_dir, .. } => {
                                DropTargetKind::Breadcrumb(target_dir.clone())
                            }
                        };
                        *intent = resolve_drop_intent(
                            *source_pane,
                            t.pane(),
                            t.dir().clone(),
                            &target_kind,
                            *button,
                            modifiers,
                        );
                        *hover = target;
                    } else {
                        *intent = DropIntent::Ignored;
                        *hover = None;
                    }
                } else {
                    *intent = DropIntent::Ignored;
                    *hover = None;
                }
            }
            vec![]
        }
        UiAction::GestureHoverTab(hover_tab_next) => {
            if let GestureState::DraggingTab { hover_tab, .. } = &mut state.gesture {
                *hover_tab = hover_tab_next;
            }
            vec![]
        }
        UiAction::GestureRelease {
            position,
            button,
            modifiers,
        } => handle_gesture_release(state, position, button, modifiers),
        UiAction::GestureCancel => {
            state.gesture.reset();
            vec![]
        }
        UiAction::GestureCursorLeftWindow(modifiers) => {
            // A column resize / reorder gesture must not stay stuck when the
            // pointer leaves the window (the release event never arrives).
            if matches!(
                state.gesture,
                GestureState::ResizingColumn { .. } | GestureState::DraggingColumn { .. }
            ) {
                state.gesture.reset();
                return vec![];
            }
            if cfg!(any(target_os = "macos", windows)) {
                if let GestureState::Dragging {
                    button: DragButton::Left,
                    sources,
                    ..
                } = state.gesture.clone()
                {
                    if !sources.is_empty() {
                        state.gesture.reset();
                        return vec![Effect::StartExternalDrag {
                            paths: sources,
                            allow_move: modifiers.shift,
                        }];
                    }
                }
            }
            vec![]
        }
        UiAction::ExternalFilesDropped { paths, target_dir } => {
            if is_valid_paths_drop(&paths, &target_dir) {
                start_transfer(state, TransferKind::Copy, paths, target_dir)
            } else {
                vec![]
            }
        }
        UiAction::RightDragChoose { kind } => {
            let ModalState::RightDragMenu {
                sources,
                target_dir,
                ..
            } = state.modal.clone()
            else {
                return vec![];
            };
            let mut effects = close_modal(state);
            if let Some(k) = kind {
                effects.extend(start_transfer(state, k, sources, target_dir));
            }
            effects
        }

        // ---- Modal / window lifecycle ----------------------------------------------
        UiAction::MenuInvoke(inner) => {
            let mut effects = if state.modal.is_menu() {
                state.modal = ModalState::None;
                vec![Effect::Ui(UiEffect::Focus(ModalFocusTarget::MainWindow))]
            } else {
                vec![]
            };
            effects.extend(reduce(state, *inner));
            effects
        }
        UiAction::ModalKey(mk) => handle_modal_key(state, mk),
        UiAction::CloseModal => {
            if matches!(state.modal, ModalState::Conflict { .. }) {
                // Never silently drop a conflict responder while a transfer is active.
                return vec![];
            }
            close_modal(state)
        }
        UiAction::DismissToast => {
            state.toast = None;
            vec![]
        }
        UiAction::WindowResized { width, height } => {
            if width.is_finite() && height.is_finite() && width >= 400.0 && height >= 300.0 {
                state.window_size = (width, height);
                state.config.window_geometry.width = width;
                state.config.window_geometry.height = height;
            }
            vec![]
        }
        UiAction::WindowMoved { x, y } => {
            if x.is_finite() && y.is_finite() && x > -30000.0 && y > -30000.0 {
                state.config.window_geometry.x = Some(x);
                state.config.window_geometry.y = Some(y);
            }
            vec![]
        }
        UiAction::WindowUnfocused => {
            state.gesture.reset();
            vec![]
        }
        UiAction::WindowCloseRequested | UiAction::Quit => {
            if state.transfer.active.is_some()
                || state.transfer.active_archive.is_some()
                || matches!(state.modal, ModalState::Conflict { .. })
            {
                return show_toast(
                    state,
                    "Wait for or cancel active transfers before closing".into(),
                    true,
                );
            }
            if !state.persist_enabled {
                return vec![Effect::Ui(UiEffect::Quit)];
            }
            state.closing = true;
            persist_only(state)
        }
    }
}

pub fn apply(state: &mut AppState, event: BackendEvent) -> Vec<Effect> {
    match event {
        BackendEvent::DirLoaded {
            pane,
            generation,
            path,
            result,
        } => {
            if !state.generations.pane.is_current(pane, generation)
                || state.pane(pane).current_path() != &path
            {
                return vec![];
            }
            let locale = state.config.locale;
            let slot = pane_idx(pane);
            let p = state.pane_mut(pane);
            p.is_loading = false;
            match result {
                Ok(entries) => {
                    p.last_error = None;
                    p.set_entries_with_locale(entries, locale);
                    if matches!(path, VfsPath::Drives) {
                        sort_drives_entries(state, pane);
                    }
                    let want_sel = if slot == 0 {
                        std::mem::take(&mut state.pending_select_cursor.0)
                    } else {
                        std::mem::take(&mut state.pending_select_cursor.1)
                    };
                    if want_sel {
                        if let Some(cur) = state.pane(pane).cursor_entry().map(|e| e.path.clone()) {
                            state.pane_mut(pane).selected_paths.insert(cur);
                        }
                    }
                }
                Err(err) => {
                    p.set_entries_with_locale(Vec::new(), locale);
                    p.last_error = Some(err);
                }
            }
            if slot == 0 {
                state.last_loaded_path.0 = Some(path);
            } else {
                state.last_loaded_path.1 = Some(path);
            }
            let mut effects = vec![Effect::Ui(UiEffect::EnsureCursorVisible(pane))];
            if state.config.use_native_icons && !state.pane(pane).entries.is_empty() {
                let reqs: Vec<(String, PathBuf, bool, String)> = state
                    .pane(pane)
                    .entries
                    .iter()
                    .take(256)
                    .map(|e| {
                        let key =
                            rc_platform::native_icon_cache_key(&e.path, e.is_dir(), &e.extension);
                        (key, e.path.clone(), e.is_dir(), e.extension.clone())
                    })
                    .collect();
                effects.push(Effect::RequestNativeIcons(reqs));
            }
            effects
        }
        BackendEvent::DrivesLoaded(drives) => {
            if state.drives == drives {
                return vec![];
            }
            state.drives = drives;
            let mut effects = vec![];
            for pane in [PaneId::Left, PaneId::Right] {
                if matches!(state.pane(pane).current_path(), VfsPath::Drives) {
                    effects.push(reload(state, pane));
                }
            }
            effects
        }
        BackendEvent::FsChanged(changed_dir) => {
            let mut effects = vec![];
            for pane in [PaneId::Left, PaneId::Right] {
                if state
                    .pane(pane)
                    .current_path()
                    .as_local()
                    .is_some_and(|p| paths_equal(p, changed_dir.as_path()))
                {
                    effects.push(reload(state, pane));
                }
            }
            effects
        }
        BackendEvent::OpenFinished(result) => {
            if let Err(err) = result {
                state.status = Some(err.clone());
                return show_toast(state, err, true);
            }
            vec![]
        }
        BackendEvent::RenameFinished {
            pane,
            old_path,
            new_path,
            result,
        } => match result {
            Ok(()) => {
                if remove_path_from_set(&mut state.cut_paths, &old_path) {
                    state.cut_paths.insert(new_path.clone());
                }
                state.virtual_lists.rename_in_memory(&old_path, &new_path);
                for p_id in [PaneId::Left, PaneId::Right] {
                    let p = state.pane_mut(p_id);
                    remove_path_from_set(&mut p.selected_paths, &old_path);
                    if let Some(sz) = remove_path_from_map(&mut p.folder_sizes, &old_path) {
                        p.folder_sizes.insert(new_path.clone(), sz);
                    }
                }
                if let Some(parent) = new_path.parent() {
                    if state
                        .pane(pane)
                        .current_path()
                        .as_local()
                        .is_some_and(|d| paths_equal(d, parent))
                    {
                        if let Some(name) = new_path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                        {
                            state.pane_mut(pane).pending_cursor_name = Some(name);
                        }
                    }
                }
                let mut effects = vec![];
                for p_id in [PaneId::Left, PaneId::Right] {
                    let cur = state.pane(p_id).current_path();
                    let affected = matches!(cur, VfsPath::VirtualList { .. })
                        || cur.as_local().is_some_and(|d| {
                            is_child_of(&old_path, d) || is_child_of(&new_path, d)
                        });
                    if affected {
                        effects.push(reload(state, p_id));
                    }
                }
                effects
            }
            Err(err) => show_toast(state, err, true),
        },
        BackendEvent::CreateItemFinished {
            pane,
            created_path,
            result,
            ..
        } => match result {
            Ok(()) => {
                if let Some(parent) = created_path.parent() {
                    if state
                        .pane(pane)
                        .current_path()
                        .as_local()
                        .is_some_and(|d| paths_equal(d, parent))
                    {
                        if let Some(name) = created_path
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                        {
                            state.pane_mut(pane).pending_cursor_name = Some(name);
                        }
                    }
                }
                let mut effects = vec![];
                for p_id in [PaneId::Left, PaneId::Right] {
                    if state
                        .pane(p_id)
                        .current_path()
                        .as_local()
                        .is_some_and(|d| is_child_of(&created_path, d))
                    {
                        effects.push(reload(state, p_id));
                    }
                }
                effects
            }
            Err(err) => show_toast(state, err, true),
        },
        BackendEvent::DeleteFinished {
            pane: _,
            succeeded,
            message,
            is_error,
        } => {
            if !succeeded.is_empty() {
                state.virtual_lists.remove_in_memory(&succeeded);
                for p in &succeeded {
                    remove_path_from_set(&mut state.cut_paths, p);
                    for p_id in [PaneId::Left, PaneId::Right] {
                        let ps = state.pane_mut(p_id);
                        remove_path_from_set(&mut ps.selected_paths, p);
                        remove_path_from_map(&mut ps.folder_sizes, p);
                    }
                }
            }
            let mut effects = vec![];
            for p_id in [PaneId::Left, PaneId::Right] {
                let cur = state.pane(p_id).current_path();
                let affected = matches!(cur, VfsPath::VirtualList { .. })
                    || cur
                        .as_local()
                        .is_some_and(|d| succeeded.iter().any(|p| is_child_of(p, d)));
                if affected {
                    effects.push(reload(state, p_id));
                }
            }
            if let Some(msg) = message {
                effects.extend(show_toast(state, msg, is_error));
            }
            effects
        }
        BackendEvent::ClipboardWritten { count, result } => match result {
            Ok(()) => {
                if let Some(next_cut) = state.pending_cut_paths.take() {
                    state.cut_paths = next_cut;
                }
                let msg = format!(
                    "{} ({count})",
                    t(state.config.locale, TextKey::StatusClipboardUpdated)
                );
                show_toast(state, msg, false)
            }
            Err(err) => {
                state.pending_cut_paths = None;
                show_toast(state, err, true)
            }
        },
        BackendEvent::ClipboardPasted { dst_dir, result } => match result {
            Ok(files) => {
                let kind = match files.op {
                    ClipboardOp::Copy => TransferKind::Copy,
                    ClipboardOp::Cut => TransferKind::Move,
                };
                start_transfer(state, kind, files.paths, dst_dir)
            }
            Err(err) => show_toast(state, err, true),
        },
        BackendEvent::PruneCutPaths(stale) => {
            for p in stale {
                remove_path_from_set(&mut state.cut_paths, &p);
            }
            vec![]
        }
        BackendEvent::Transfer { job_id, event } => apply_transfer_event(state, job_id, event),
        BackendEvent::ArchiveProgress {
            generation,
            progress,
        } => {
            if generation == state.generations.archive {
                if let Some(act) = &mut state.transfer.active_archive {
                    act.progress = progress;
                }
            }
            vec![]
        }
        BackendEvent::ArchiveFinished {
            generation,
            target_dir,
            output_path,
            message,
            is_error,
            cancelled,
        } => {
            let is_current = generation == state.generations.archive;
            if is_current {
                state.transfer.active_archive = None;
            }
            let mut effects = vec![];
            if !cancelled {
                for pane in [PaneId::Left, PaneId::Right] {
                    if state
                        .pane(pane)
                        .current_path()
                        .as_local()
                        .is_some_and(|p| paths_equal(p, target_dir.as_path()))
                    {
                        if is_current {
                            if let Some(out) = &output_path {
                                if let Some(name) =
                                    out.file_name().map(|n| n.to_string_lossy().into_owned())
                                {
                                    state.pane_mut(pane).pending_cursor_name = Some(name);
                                }
                            }
                        }
                        state.pane_mut(pane).folder_sizes.clear();
                        effects.push(reload(state, pane));
                    }
                }
            }
            if is_current {
                effects.extend(show_toast(state, message, is_error));
            }
            effects
        }
        BackendEvent::Search { generation, event } => {
            if generation != state.generations.search {
                return vec![];
            }
            if let ModalState::Search {
                hits,
                searching,
                scanned,
                matched,
                error,
                ..
            } = &mut state.modal
            {
                match event {
                    SearchEvent::Hit(hit) => {
                        hits.push(hit);
                        *matched = hits.len();
                    }
                    SearchEvent::Done {
                        scanned: sc,
                        matched: ma,
                    } => {
                        *searching = false;
                        *scanned = sc;
                        *matched = ma;
                    }
                    SearchEvent::Error(err) => {
                        *searching = false;
                        *error = Some(err);
                    }
                }
            }
            vec![]
        }
        BackendEvent::SearchEngineInfo { generation, engine } => {
            if generation == state.generations.search {
                if let ModalState::Search { engine: eng, .. } = &mut state.modal {
                    *eng = Some(engine);
                }
            }
            vec![]
        }
        BackendEvent::QuickJumpResults {
            generation,
            hits,
            engine,
            done,
        } => {
            if generation != state.generations.quick_jump {
                return vec![];
            }
            if let ModalState::QuickJump {
                hits: h_ref,
                engine: e_ref,
                searching,
                selected_idx,
                ..
            } = &mut state.modal
            {
                *h_ref = hits;
                *e_ref = Some(engine);
                if done {
                    *searching = false;
                }
                if *selected_idx >= h_ref.len() {
                    *selected_idx = 0;
                }
            }
            vec![]
        }
        BackendEvent::FolderSizeProgress {
            generation,
            stats,
            done,
            cancelled,
        } => {
            if generation != state.generations.folder_size {
                return vec![];
            }
            if let ModalState::FolderSize {
                targets,
                stats: s_ref,
                calculating,
                cancelled: c_ref,
                ..
            } = &mut state.modal
            {
                *s_ref = stats;
                if done || cancelled {
                    *calculating = false;
                    *c_ref = cancelled;
                    if done && !cancelled && targets.len() == 1 {
                        let t_path = targets[0].clone();
                        state
                            .model
                            .left
                            .folder_sizes
                            .insert(t_path.clone(), stats.bytes);
                        state.model.right.folder_sizes.insert(t_path, stats.bytes);
                    }
                }
            }
            vec![]
        }
        BackendEvent::PropsFolderSizeReady {
            generation,
            path,
            size,
        } => {
            if generation != state.generations.props_measure {
                return vec![];
            }
            if let Some(bytes) = size {
                state.model.left.folder_sizes.insert(path.clone(), bytes);
                state.model.right.folder_sizes.insert(path.clone(), bytes);
            }
            if let ModalState::Properties {
                path: mp,
                folder_size,
                measuring,
                ..
            } = &mut state.modal
            {
                if paths_equal(mp, &path) {
                    if let Some(bytes) = size {
                        *folder_size = Some(bytes);
                    }
                    *measuring = false;
                }
            }
            vec![]
        }
        BackendEvent::NativeIconReady { .. } | BackendEvent::NativeIconFailed { .. } => {
            // Decoded & cached in App view-state so `image::Handle` is never recreated per frame.
            vec![]
        }
        BackendEvent::NativePropertiesFallback { pane, path } => {
            reduce(state, UiAction::OpenProperties { pane, path })
        }
        BackendEvent::SendToTargetsLoaded {
            pane,
            paths,
            targets,
            position,
        } => open_modal(
            state,
            ModalState::SendToMenu {
                pane,
                paths,
                targets,
                position,
            },
        ),
        BackendEvent::SendToDone { message, is_error } => show_toast(state, message, is_error),
        BackendEvent::DefaultFmStatus {
            active,
            message,
            is_error,
        } => {
            if let Some(a) = active {
                state.default_fm_active = a;
            }
            if let Some(msg) = message {
                show_toast(state, msg, is_error)
            } else {
                vec![]
            }
        }
        BackendEvent::IncomingInstanceResolved { items, new_tab } => {
            let mut effects = vec![Effect::BringWindowToFront];
            let pane = state.model.active;
            let slot = pane_idx(pane);
            for (i, (vfs_path, select_name, should_select)) in items.into_iter().enumerate() {
                if i == 0 && !new_tab {
                    effects.extend(navigate_pane(state, pane, vfs_path));
                } else {
                    effects.extend(open_tab_at(state, pane, vfs_path));
                }
                if let Some(name) = select_name {
                    state.pane_mut(pane).pending_cursor_name = Some(name);
                    if slot == 0 {
                        state.pending_select_cursor.0 = should_select;
                    } else {
                        state.pending_select_cursor.1 = should_select;
                    }
                }
            }
            effects
        }
        BackendEvent::IncomingInstance(msg) => {
            let mut effects = vec![Effect::BringWindowToFront];
            let pane = state.model.active;
            let slot = pane_idx(pane);
            for (i, raw) in msg.paths.into_iter().enumerate() {
                let text = raw.to_string_lossy();
                let (vfs_path, select_name, should_select) = if text.eq_ignore_ascii_case("drives:")
                    || text.eq_ignore_ascii_case("this pc")
                    || text == "此电脑"
                {
                    (VfsPath::Drives, None, false)
                } else {
                    let target_dir = if msg.select {
                        raw.parent()
                            .map(Path::to_path_buf)
                            .unwrap_or_else(|| raw.clone())
                    } else {
                        raw.clone()
                    };
                    let sel_name = if msg.select {
                        raw.file_name().map(|n| n.to_string_lossy().into_owned())
                    } else {
                        None
                    };
                    (VfsPath::Local(target_dir), sel_name, msg.select)
                };
                if i == 0 && !msg.new_tab {
                    effects.extend(navigate_pane(state, pane, vfs_path));
                } else {
                    effects.extend(open_tab_at(state, pane, vfs_path));
                }
                if let Some(name) = select_name {
                    state.pane_mut(pane).pending_cursor_name = Some(name);
                    if slot == 0 {
                        state.pending_select_cursor.0 = should_select;
                    } else {
                        state.pending_select_cursor.1 = should_select;
                    }
                }
            }
            effects
        }
        BackendEvent::ToastClear { token } => {
            if state.toast.as_ref().is_some_and(|t| t.token == token) {
                state.toast = None;
            }
            vec![]
        }
        BackendEvent::PersistFinished { generation, result } => {
            // A newer snapshot was issued in the meantime: this result describes
            // outdated state, so neither the error nor the quit may act on it.
            if generation != state.persist_generation {
                return vec![];
            }
            if let Err(err) = result {
                state.status = Some(err.clone());
                if !state.closing {
                    return show_toast(state, err, true);
                }
            }
            if state.closing {
                return vec![Effect::Ui(UiEffect::Quit)];
            }
            vec![]
        }
        BackendEvent::ExternalDragFinished { result, paths } => {
            if !matches!(result, rc_platform::ExternalDragResult::Moved) || paths.is_empty() {
                return vec![];
            }
            state.virtual_lists.remove_in_memory(&paths);
            for p in &paths {
                remove_path_from_set(&mut state.cut_paths, p);
                for p_id in [PaneId::Left, PaneId::Right] {
                    let ps = state.pane_mut(p_id);
                    remove_path_from_set(&mut ps.selected_paths, p);
                    remove_path_from_map(&mut ps.folder_sizes, p);
                }
            }
            let mut effects = vec![];
            for p_id in [PaneId::Left, PaneId::Right] {
                let cur = state.pane(p_id).current_path();
                let affected = matches!(cur, VfsPath::VirtualList { .. })
                    || cur
                        .as_local()
                        .is_some_and(|d| paths.iter().any(|p| is_child_of(p, d)));
                if affected {
                    effects.push(reload(state, p_id));
                }
            }
            effects
        }
    }
}

// ---- Internal helpers ----------------------------------------------------------------

/// Remove `path` from a set of paths, ignoring platform path differences
/// (on Windows: case and the `\\?\` extended-length prefix).
fn remove_path_from_set(set: &mut HashSet<PathBuf>, path: &Path) -> bool {
    if set.remove(path) {
        return true;
    }
    let mut removed = false;
    let candidates: Vec<PathBuf> = set
        .iter()
        .filter(|p| paths_equal(p, path))
        .cloned()
        .collect();
    for c in candidates {
        set.remove(&c);
        removed = true;
    }
    removed
}

/// Remove `path` from a map keyed by path, ignoring platform path differences.
fn remove_path_from_map(map: &mut HashMap<PathBuf, u64>, path: &Path) -> Option<u64> {
    if let Some(v) = map.remove(path) {
        return Some(v);
    }
    let candidates: Vec<PathBuf> = map
        .keys()
        .filter(|p| paths_equal(p, path))
        .cloned()
        .collect();
    let mut removed = None;
    for c in candidates {
        if let Some(v) = map.remove(&c) {
            removed = Some(v);
        }
    }
    removed
}

/// True when `child` lives directly inside `dir`.
fn is_child_of(child: &Path, dir: &Path) -> bool {
    same_parent(child, dir)
}

fn pane_idx(pane: PaneId) -> usize {
    match pane {
        PaneId::Left => 0,
        PaneId::Right => 1,
    }
}

fn drop_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn reset_pane_selection(state: &mut AppState, pane: PaneId) {
    let p = state.pane_mut(pane);
    p.selected_paths.clear();
    p.selection_anchor = None;
    p.pending_cursor_name = None;
}

fn reload(state: &mut AppState, pane: PaneId) -> Effect {
    let generation = state.generations.pane.bump(pane);
    let p = state.pane_mut(pane);
    p.is_loading = true;
    Effect::LoadDir {
        pane,
        generation,
        path: p.current_path().clone(),
        include_hidden: p.show_hidden,
    }
}

fn navigate_pane(state: &mut AppState, pane: PaneId, target: VfsPath) -> Vec<Effect> {
    // Drop any in-flight row/blank gesture so the release event of a double-click
    // never lands on the same index in the newly opened directory.
    state.gesture.reset();
    state.model.active = pane;
    let p = state.pane_mut(pane);
    p.tabs.navigate(target);
    p.clear_selection();
    p.clear_quick_filter();
    p.selection_anchor = None;
    p.cursor_index = 0;
    let mut effects = vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
    push_watch_and_persist(state, &mut effects);
    effects
}

fn open_tab_at(state: &mut AppState, pane: PaneId, path: VfsPath) -> Vec<Effect> {
    state.gesture.reset();
    state.model.active = pane;
    let p = state.pane_mut(pane);
    p.tabs.open_tab(path, true);
    p.clear_selection();
    p.selection_anchor = None;
    p.cursor_index = 0;
    let mut effects = vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))];
    push_watch_and_persist(state, &mut effects);
    effects
}

fn open_index(state: &mut AppState, pane: PaneId, index: usize) -> Vec<Effect> {
    let Some(entry) = state
        .pane(pane)
        .visible_entries()
        .nth(index)
        .map(|e| (e.path.clone(), e.is_dir()))
    else {
        return vec![];
    };
    let (path, is_dir) = entry;
    if !is_dir {
        return vec![Effect::OpenWithSystem(path)];
    }
    navigate_pane(state, pane, VfsPath::Local(path))
}

fn push_persist(state: &mut AppState, effects: &mut Vec<Effect>) {
    if !state.persist_enabled {
        return;
    }
    // Every snapshot carries the generation it was created with. A result that
    // arrives for an older generation is stale and must not be acted upon.
    state.persist_generation = state.persist_generation.wrapping_add(1);
    let generation = state.persist_generation;
    effects.push(Effect::PersistState {
        generation,
        paths: state.paths.clone(),
        config: Box::new(state.config.clone()),
        hotlist: Box::new(state.hotlist.clone()),
        keymap: Box::new(state.keymap.clone()),
        tabs: Box::new(state.persisted_tabs()),
    });
}

fn persist_only(state: &mut AppState) -> Vec<Effect> {
    let mut effects = vec![];
    push_persist(state, &mut effects);
    effects
}

fn push_watch_and_persist(state: &mut AppState, effects: &mut Vec<Effect>) {
    // Always emit WatchDirs (even when empty) so the watcher clears stale directories
    // after both panes leave local filesystems (e.g. Drives / VirtualList).
    let watched = state.watched_dirs();
    effects.push(Effect::WatchDirs(watched));
    push_persist(state, effects);
}

fn show_toast(state: &mut AppState, message: String, is_error: bool) -> Vec<Effect> {
    let token = state.generations.bump_toast();
    state.toast = Some(ToastState {
        message,
        is_error,
        token,
    });
    vec![Effect::ScheduleToastClear {
        token,
        delay_ms: TOAST_DURATION_MS,
    }]
}

fn cancel_modal_workers(state: &mut AppState) -> Vec<Effect> {
    let mut effects = vec![];
    match &state.modal {
        ModalState::Search {
            searching: true, ..
        } => {
            state.generations.bump_search();
            effects.push(Effect::CancelWorker(WorkerKey::Search));
        }
        ModalState::QuickJump { .. } => {
            state.generations.bump_quick_jump();
            effects.push(Effect::CancelWorker(WorkerKey::QuickJump));
        }
        ModalState::FolderSize {
            calculating: true, ..
        } => {
            state.generations.bump_folder_size();
            effects.push(Effect::CancelWorker(WorkerKey::FolderSize));
        }
        ModalState::Properties {
            measuring: true, ..
        } => {
            state.generations.bump_props_measure();
            effects.push(Effect::CancelWorker(WorkerKey::PropsMeasure));
        }
        _ => {}
    }
    effects
}

fn open_modal(state: &mut AppState, next: ModalState) -> Vec<Effect> {
    // Never overwrite an active Conflict modal: dropping its `flume::Sender` would
    // silently cancel the running transfer job.
    if matches!(state.modal, ModalState::Conflict { .. })
        && !matches!(next, ModalState::Conflict { .. })
    {
        return show_toast(
            state,
            "Resolve the active file conflict first".into(),
            false,
        );
    }
    let effects = cancel_modal_workers(state);
    state.modal = next;
    effects
}

fn close_modal(state: &mut AppState) -> Vec<Effect> {
    close_modal_inner(state, false)
}

fn close_modal_inner(state: &mut AppState, save_settings: bool) -> Vec<Effect> {
    let mut effects = cancel_modal_workers(state);
    let mut persist_settings = false;
    let settings_action = match &state.modal {
        ModalState::Settings(draft) => Some((save_settings, draft.initial_config.clone())),
        _ => None,
    };
    if let Some((save, initial_cfg)) = settings_action {
        if save {
            persist_settings = true;
        } else {
            let show_hidden_changed = state.config.show_hidden != initial_cfg.show_hidden;
            let resort_needed = state.config.locale != initial_cfg.locale
                || state.config.dirs_first != initial_cfg.dirs_first;
            state.config = *initial_cfg;
            state.model.split = state.config.split_layout;
            state.model.left.show_hidden = state.config.show_hidden;
            state.model.right.show_hidden = state.config.show_hidden;
            if resort_needed {
                let loc = state.config.locale;
                let df = state.config.dirs_first;
                let mut lspec = state.model.left.sort_spec;
                lspec.dirs_first = df;
                state.model.left.resort_with_locale(lspec, loc);
                let mut rspec = state.model.right.sort_spec;
                rspec.dirs_first = df;
                state.model.right.resort_with_locale(rspec, loc);
            }
            if show_hidden_changed {
                effects.push(reload(state, PaneId::Left));
                effects.push(reload(state, PaneId::Right));
            }
        }
    }
    if let Some(next_conflict) = state.transfer.pending_conflicts.pop_front() {
        state.modal = ModalState::Conflict {
            info: next_conflict.info,
            respond: next_conflict.respond,
            apply_to_all: false,
        };
    } else {
        state.modal = ModalState::None;
        effects.push(Effect::Ui(UiEffect::Focus(ModalFocusTarget::MainWindow)));
    }
    if persist_settings {
        push_persist(state, &mut effects);
    }
    effects
}

fn start_transfer_to_opposite(state: &mut AppState, kind: TransferKind) -> Vec<Effect> {
    let active = state.model.active;
    if matches!(state.pane(active).current_path(), VfsPath::Drives) {
        return vec![];
    }
    let sources = state.pane(active).effective_selection();
    let Some(dst_dir) = state
        .pane(active.opposite())
        .current_path()
        .as_local()
        .map(PathBuf::from)
    else {
        return vec![];
    };
    start_transfer(state, kind, sources, dst_dir)
}

fn start_transfer(
    state: &mut AppState,
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dst_dir: PathBuf,
) -> Vec<Effect> {
    if sources.is_empty() {
        return vec![];
    }
    if state.transfer.active.is_some() {
        state.transfer.queue.push_back(QueuedTransfer {
            kind,
            sources,
            dst_dir,
        });
        let msg = format!(
            "{} ({})",
            t(state.config.locale, TextKey::StatusTransferQueued),
            state.transfer.queue.len()
        );
        return show_toast(state, msg, false);
    }
    let job_id = state.generations.alloc_job_id();
    state.transfer.active = Some(ActiveTransferState {
        job_id,
        progress: rc_core::TransferProgress {
            job_id,
            kind,
            status: TransferStatus::Pending,
            current_file: None,
            bytes_done: 0,
            bytes_total: 0,
            files_done: 0,
            files_total: sources.len(),
            bytes_per_sec: 0,
            error: None,
        },
        sources: sources.clone(),
        dst_dir: dst_dir.clone(),
    });
    vec![Effect::StartTransfer {
        job_id,
        kind,
        sources,
        dst_dir,
    }]
}

fn apply_transfer_event(state: &mut AppState, job_id: u64, event: TransferEventMsg) -> Vec<Effect> {
    match event {
        TransferEventMsg::Progress(prog) => {
            if let Some(act) = &mut state.transfer.active {
                if act.job_id == job_id {
                    act.progress = prog;
                }
            }
            vec![]
        }
        TransferEventMsg::Conflict { info, respond } => {
            if matches!(state.modal, ModalState::Conflict { .. }) {
                state
                    .transfer
                    .pending_conflicts
                    .push_back(PendingConflict { info, respond });
                vec![]
            } else if state.modal.is_open() {
                // Another modal (e.g. Settings) is open. Overwriting it would
                // throw away its draft (and the config snapshot it needs to
                // revert live previews). Queue the conflict instead: it is
                // shown as soon as the current modal is closed.
                state
                    .transfer
                    .pending_conflicts
                    .push_back(PendingConflict { info, respond });
                show_toast(
                    state,
                    "A file conflict is waiting - close the current dialog first".into(),
                    false,
                )
            } else {
                open_modal(
                    state,
                    ModalState::Conflict {
                        info,
                        respond,
                        apply_to_all: false,
                    },
                )
            }
        }
        TransferEventMsg::Finished(prog) => {
            // Drop any stale queued conflicts for the finished job.
            state
                .transfer
                .pending_conflicts
                .retain(|c| c.info.job_id != job_id);
            if matches!(&state.modal, ModalState::Conflict { info, .. } if info.job_id == job_id) {
                if let Some(next) = state.transfer.pending_conflicts.pop_front() {
                    state.modal = ModalState::Conflict {
                        info: next.info,
                        respond: next.respond,
                        apply_to_all: false,
                    };
                } else {
                    state.modal = ModalState::None;
                }
            }

            let active_sources = if state
                .transfer
                .active
                .as_ref()
                .is_some_and(|a| a.job_id == job_id)
            {
                state
                    .transfer
                    .active
                    .take()
                    .map(|a| a.sources)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            state.model.left.folder_sizes.clear();
            state.model.right.folder_sizes.clear();
            let mut effects = vec![reload(state, PaneId::Left), reload(state, PaneId::Right)];
            if prog.kind == TransferKind::Move
                && !active_sources.is_empty()
                && !state.cut_paths.is_empty()
            {
                effects.push(Effect::PruneCutPaths(active_sources));
            }
            let locale = state.config.locale;
            let (msg, is_error) = match prog.status {
                TransferStatus::Completed => (
                    format!(
                        "{}: {}",
                        t(locale, TextKey::StatusDoneFiles),
                        prog.files_done
                    ),
                    false,
                ),
                TransferStatus::Cancelled => {
                    (t(locale, TextKey::StatusCancelled).to_string(), false)
                }
                TransferStatus::Failed => (
                    prog.error
                        .unwrap_or_else(|| t(locale, TextKey::StatusFailed).to_string()),
                    true,
                ),
                _ => (t(locale, TextKey::StatusDoneFiles).to_string(), false),
            };
            effects.extend(show_toast(state, msg, is_error));

            // Drain next queued transfer if any.
            if let Some(next) = state.transfer.queue.pop_front() {
                effects.extend(start_transfer(state, next.kind, next.sources, next.dst_dir));
            }
            effects
        }
    }
}

fn request_delete_paths(
    state: &mut AppState,
    pane: PaneId,
    paths: Vec<PathBuf>,
    permanent: bool,
) -> Vec<Effect> {
    if paths.is_empty() {
        return vec![];
    }
    if !permanent && !state.config.confirm_trash_delete {
        return vec![Effect::DeletePaths {
            pane,
            paths,
            permanent: false,
        }];
    }
    open_modal(
        state,
        ModalState::ConfirmDelete {
            pane,
            paths,
            permanent,
        },
    )
}

fn open_rename_modal(
    state: &mut AppState,
    pane: PaneId,
    target_path: PathBuf,
    is_dir: bool,
) -> Vec<Effect> {
    let text = drop_name(&target_path);
    let r = rename_stem_range(&text, is_dir);
    let mut effects = open_modal(
        state,
        ModalState::Rename {
            pane,
            target_path,
            is_dir,
            text,
            stem_selected: true,
            error: None,
        },
    );
    effects.push(Effect::Ui(UiEffect::Focus(
        ModalFocusTarget::ModalTextInput,
    )));
    effects.push(Effect::Ui(UiEffect::SelectRange {
        target: ModalFocusTarget::ModalTextInput,
        start: r.start,
        end: r.end,
    }));
    effects
}

fn submit_modal(state: &mut AppState) -> Vec<Effect> {
    match state.modal.clone() {
        ModalState::Rename {
            pane,
            target_path,
            text,
            ..
        } => {
            let trimmed = text.trim();
            if let Err(err) = validate_item_name(trimmed) {
                if let ModalState::Rename { error, .. } = &mut state.modal {
                    *error = Some(err.to_string());
                }
                return vec![];
            }
            let mut effects = close_modal(state);
            effects.push(Effect::RenameItem {
                pane,
                target: target_path,
                new_name: trimmed.to_string(),
            });
            effects
        }
        ModalState::NewItem {
            pane, is_dir, text, ..
        } => {
            let trimmed = text.trim();
            if let Err(err) = validate_item_name(trimmed) {
                if let ModalState::NewItem { error, .. } = &mut state.modal {
                    *error = Some(err.to_string());
                }
                return vec![];
            }
            let Some(parent) = state
                .pane(pane)
                .current_path()
                .as_local()
                .map(PathBuf::from)
            else {
                return close_modal(state);
            };
            let mut effects = close_modal(state);
            effects.push(Effect::CreateItem {
                pane,
                parent,
                name: trimmed.to_string(),
                is_dir,
            });
            effects
        }
        ModalState::AddressBar { pane, text, .. } => {
            let expanded = expand_address_input(&text);
            if expanded.is_empty() {
                if let ModalState::AddressBar { error, .. } = &mut state.modal {
                    *error = Some("Path cannot be empty".into());
                }
                return vec![];
            }
            let path = if expanded.eq_ignore_ascii_case("drives:")
                || expanded.eq_ignore_ascii_case("this pc")
                || expanded == "此电脑"
            {
                VfsPath::Drives
            } else {
                VfsPath::Local(PathBuf::from(expanded))
            };
            let mut effects = close_modal(state);
            effects.extend(navigate_pane(state, pane, path));
            effects
        }
        ModalState::TabAlias { .. } => reduce(state, UiAction::SubmitTabAlias),
        ModalState::ConfirmDelete { .. } => reduce(state, UiAction::ConfirmDeleteExecute),
        ModalState::ConfirmCloseLockedTab { pane, tab_id, .. } => {
            reduce(state, UiAction::ForceCloseTabById { pane, tab_id })
        }
        ModalState::Search { .. } => start_search(state),
        ModalState::QuickJump {
            selected_idx,
            action_menu_open,
            action_idx,
            hits,
            ..
        } => {
            if hits.is_empty() {
                return vec![];
            }
            let action = if action_menu_open {
                match action_idx {
                    0 => QuickJumpAction::Open,
                    1 => QuickJumpAction::Locate,
                    2 => QuickJumpAction::NewTab,
                    3 => QuickJumpAction::OppositePane,
                    4 => QuickJumpAction::CopyPath,
                    5 => QuickJumpAction::OpenTerminal,
                    _ => QuickJumpAction::RevealInSystem,
                }
            } else {
                QuickJumpAction::Open
            };
            execute_quick_jump_action(state, selected_idx, action)
        }
        ModalState::Hotlist { new_label } => {
            if let Some(path) = state
                .pane(state.model.active)
                .current_path()
                .as_local()
                .map(PathBuf::from)
            {
                let mut effects = reduce(
                    state,
                    UiAction::AddHotlistItem {
                        label: new_label,
                        path,
                    },
                );
                effects.extend(close_modal(state));
                effects
            } else {
                close_modal(state)
            }
        }
        ModalState::Settings(_) => close_modal_inner(state, true),
        ModalState::About { .. } => close_modal(state),
        _ => vec![],
    }
}

fn start_search(state: &mut AppState) -> Vec<Effect> {
    let (root, name_pattern, content_pattern, case_sensitive, use_regex, include_subdirs) =
        match &mut state.modal {
            ModalState::Search {
                root,
                name_query,
                content_query,
                case_sensitive,
                use_regex,
                include_subdirs,
                hits,
                searching,
                scanned,
                matched,
                error,
                selected_idx,
                ..
            } => {
                hits.clear();
                *scanned = 0;
                *matched = 0;
                *selected_idx = 0;
                *error = None;
                *searching = true;
                (
                    expand_address_input(root),
                    name_query.trim().to_string(),
                    (!content_query.trim().is_empty()).then(|| content_query.clone()),
                    *case_sensitive,
                    *use_regex,
                    *include_subdirs,
                )
            }
            _ => return vec![],
        };

    if !name_pattern.is_empty() {
        state.config.record_recent_search(&name_pattern);
    }
    let query = SearchQuery {
        root: PathBuf::from(root),
        name_pattern,
        content_pattern,
        use_regex,
        case_sensitive,
        include_subdirs,
        max_results: 2000,
    };
    let gen = state.generations.bump_search();
    vec![Effect::StartSearch {
        generation: gen,
        query,
        everything_instance: state.config.everything_instance.clone(),
    }]
}

fn launch_quick_jump(state: &mut AppState, query: String, scope: QuickJumpScope) -> Vec<Effect> {
    let gen = state.generations.bump_quick_jump();
    let current_dir = state
        .pane(state.model.active)
        .current_path()
        .as_local()
        .map(PathBuf::from);
    let hotlist_paths: Vec<PathBuf> = state.hotlist.items.iter().map(|i| i.path.clone()).collect();
    let recent_paths = Vec::new();
    vec![Effect::StartQuickJump {
        generation: gen,
        query,
        scope,
        current_dir,
        everything_instance: state.config.everything_instance.clone(),
        hotlist_paths,
        recent_paths,
    }]
}

fn execute_quick_jump_action(
    state: &mut AppState,
    hit_index: usize,
    action: QuickJumpAction,
) -> Vec<Effect> {
    let hit = match &state.modal {
        ModalState::QuickJump { hits, .. } => hits.get(hit_index).cloned(),
        _ => None,
    };
    let Some(hit) = hit else {
        return vec![];
    };
    let active = state.model.active;
    let target_dir = if hit.is_dir {
        hit.path.clone()
    } else {
        hit.path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| hit.path.clone())
    };
    match action {
        QuickJumpAction::Open => {
            let mut effects = close_modal(state);
            if hit.is_dir {
                effects.extend(navigate_pane(state, active, VfsPath::Local(hit.path)));
            } else {
                effects.push(Effect::OpenWithSystem(hit.path));
            }
            effects
        }
        QuickJumpAction::Locate => {
            let mut effects = close_modal(state);
            if !hit.is_dir {
                state.pane_mut(active).pending_cursor_name = Some(hit.name);
            }
            effects.extend(navigate_pane(state, active, VfsPath::Local(target_dir)));
            effects
        }
        QuickJumpAction::NewTab => {
            let mut effects = close_modal(state);
            if !hit.is_dir {
                state.pane_mut(active).pending_cursor_name = Some(hit.name);
            }
            effects.extend(open_tab_at(state, active, VfsPath::Local(target_dir)));
            effects
        }
        QuickJumpAction::OppositePane => {
            let mut effects = close_modal(state);
            let opp = active.opposite();
            if !hit.is_dir {
                state.pane_mut(opp).pending_cursor_name = Some(hit.name);
            }
            effects.extend(navigate_pane(state, opp, VfsPath::Local(target_dir)));
            effects
        }
        QuickJumpAction::CopyPath => {
            let mut effects = close_modal(state);
            effects.push(Effect::CopyTextToClipboard(
                hit.path.to_string_lossy().into_owned(),
            ));
            effects.extend(show_toast(
                state,
                t(state.config.locale, TextKey::StatusPathCopied).to_string(),
                false,
            ));
            effects
        }
        QuickJumpAction::OpenTerminal => {
            let mut effects = close_modal(state);
            effects.push(Effect::OpenTerminal(target_dir));
            effects
        }
        QuickJumpAction::RevealInSystem => {
            let mut effects = close_modal(state);
            effects.push(Effect::RevealInSystem(hit.path));
            effects
        }
    }
}

fn transfer_tab_between_panes(
    state: &mut AppState,
    source_pane: PaneId,
    source_index: usize,
    target_pane: PaneId,
    target_index: usize,
    clone: bool,
) -> Vec<Effect> {
    if source_pane == target_pane {
        if state
            .pane_mut(source_pane)
            .tabs
            .move_tab(source_index, target_index)
        {
            let mut effects = vec![];
            push_persist(state, &mut effects);
            return effects;
        }
        return vec![];
    }
    if !clone {
        // Validate and remove from source FIRST so locked or last tabs are never duplicated.
        let Some(removed) = state
            .pane_mut(source_pane)
            .tabs
            .remove_tab_for_transfer(source_index, false)
        else {
            return show_toast(
                state,
                "Cannot move a locked tab or the last remaining tab".into(),
                false,
            );
        };
        state
            .pane_mut(target_pane)
            .tabs
            .insert_cloned_tab_with_history(&removed, target_index, true, true);
    } else {
        let Some(src_tab) = state
            .pane(source_pane)
            .tabs
            .tabs()
            .get(source_index)
            .cloned()
        else {
            return vec![];
        };
        state
            .pane_mut(target_pane)
            .tabs
            .insert_cloned_tab(&src_tab, target_index, true);
    }
    state.retain_live_virtual_lists();
    reset_pane_selection(state, source_pane);
    reset_pane_selection(state, target_pane);
    state.model.active = target_pane;
    let mut effects = vec![reload(state, source_pane), reload(state, target_pane)];
    push_watch_and_persist(state, &mut effects);
    effects
}

fn handle_gesture_move(
    state: &mut AppState,
    position: Point2,
    content_y: Option<f32>,
    modifiers: DragModifiers,
) -> Vec<Effect> {
    match state.gesture.clone() {
        GestureState::Idle => vec![],
        GestureState::PressingRow {
            pane,
            sources,
            origin,
            button,
            ..
        } => {
            let threshold = match button {
                DragButton::Left => DRAG_THRESHOLD_PX,
                DragButton::Right => RIGHT_DRAG_THRESHOLD_PX,
            };
            if origin.distance(position) >= threshold && !sources.is_empty() {
                state.gesture = GestureState::Dragging {
                    source_pane: pane,
                    sources,
                    button,
                    origin,
                    current: position,
                    hover: None,
                    intent: DropIntent::Ignored,
                };
            }
            vec![]
        }
        GestureState::PressingBlank {
            pane,
            origin,
            origin_content_y,
            modifiers: start_mods,
            base_selection,
        } => {
            if origin.distance(position) >= DRAG_THRESHOLD_PX {
                let cur_cy = content_y.unwrap_or(origin_content_y + (position.y - origin.y));
                let row_h = state.config.row_height.max(16.0);
                let additive = start_mods.shift;
                let toggle = start_mods.ctrl;
                let range = marquee_row_range(
                    state.pane(pane).visible_len(),
                    row_h,
                    origin_content_y,
                    cur_cy,
                );
                apply_marquee(
                    state.pane_mut(pane),
                    &base_selection,
                    range,
                    additive,
                    toggle,
                );
                state.gesture = GestureState::Marquee {
                    pane,
                    origin,
                    origin_content_y,
                    current: position,
                    current_content_y: cur_cy,
                    additive,
                    toggle,
                    base_selection,
                };
            }
            vec![]
        }
        GestureState::Dragging {
            source_pane,
            sources,
            button,
            origin,
            hover,
            ..
        } => {
            // On macOS (AppKit + winit 0.30), `mouseExited:` (`CursorLeft`) is not reliably
            // delivered while a mouse button is held down; instead winit continues emitting
            // out-of-bounds `CursorMoved` events. Launch the native outbound drag session as
            // soon as the pointer crosses the window edge so files can be dropped onto the
            // Dock Trash, Finder, or other apps.
            let out_of_window = position.x < 0.0
                || position.y < 0.0
                || position.x > state.window_size.0
                || position.y > state.window_size.1;
            if cfg!(any(target_os = "macos", windows))
                && out_of_window
                && button == DragButton::Left
                && !sources.is_empty()
            {
                state.gesture.reset();
                return vec![Effect::StartExternalDrag {
                    paths: sources,
                    allow_move: modifiers.shift,
                }];
            }

            let intent = match &hover {
                Some(t) if is_valid_paths_drop(&sources, t.dir()) => {
                    let target_kind = match t {
                        DropTarget::PaneBlank { .. } => DropTargetKind::EmptyArea,
                        DropTarget::Subfolder { target_dir, .. } => {
                            DropTargetKind::Subfolder(target_dir.clone())
                        }
                        DropTarget::Tab { .. } => DropTargetKind::TabHeader(TabId(0)),
                        DropTarget::Breadcrumb { target_dir, .. } => {
                            DropTargetKind::Breadcrumb(target_dir.clone())
                        }
                    };
                    resolve_drop_intent(
                        source_pane,
                        t.pane(),
                        t.dir().clone(),
                        &target_kind,
                        button,
                        modifiers,
                    )
                }
                _ => DropIntent::Ignored,
            };
            state.gesture = GestureState::Dragging {
                source_pane,
                sources,
                button,
                origin,
                current: position,
                hover,
                intent,
            };
            vec![]
        }
        GestureState::Marquee {
            pane,
            origin,
            origin_content_y,
            additive,
            toggle,
            base_selection,
            ..
        } => {
            let cur_cy = content_y.unwrap_or(origin_content_y + (position.y - origin.y));
            let row_h = state.config.row_height.max(16.0);
            let range = marquee_row_range(
                state.pane(pane).visible_len(),
                row_h,
                origin_content_y,
                cur_cy,
            );
            apply_marquee(
                state.pane_mut(pane),
                &base_selection,
                range,
                additive,
                toggle,
            );
            state.gesture = GestureState::Marquee {
                pane,
                origin,
                origin_content_y,
                current: position,
                current_content_y: cur_cy,
                additive,
                toggle,
                base_selection,
            };
            vec![]
        }
        GestureState::DraggingTab {
            source_pane,
            source_index,
            label,
            origin,
            active,
            hover_tab,
            ..
        } => {
            let now_active = active || origin.distance(position) >= DRAG_THRESHOLD_PX;
            state.gesture = GestureState::DraggingTab {
                source_pane,
                source_index,
                label,
                origin,
                current: position,
                active: now_active,
                hover_tab,
            };
            vec![]
        }
        GestureState::ResizingSplit {
            origin_x,
            origin_y,
            initial_ratio,
        } => {
            if initial_ratio.is_finite() {
                match state.model.split {
                    rc_core::SplitLayout::Horizontal => {
                        if position.y.is_finite() && origin_y.is_finite() {
                            let h = (state.window_size.1
                                - super::layout::TOOLBAR_HEIGHT
                                - super::layout::STATUS_BAR_HEIGHT)
                                .max(300.0);
                            let delta = (position.y - origin_y) / h;
                            let next = initial_ratio + delta;
                            if next.is_finite() {
                                state.config.split_ratio = next.clamp(0.2, 0.8);
                            }
                        }
                    }
                    rc_core::SplitLayout::Vertical => {
                        if position.x.is_finite() && origin_x.is_finite() {
                            let sidebar_w = if state.config.show_sidebar {
                                super::layout::SIDEBAR_WIDTH
                            } else {
                                0.0
                            };
                            let w = (state.window_size.0 - sidebar_w).max(400.0);
                            let delta = (position.x - origin_x) / w;
                            let next = initial_ratio + delta;
                            if next.is_finite() {
                                state.config.split_ratio = next.clamp(0.2, 0.8);
                            }
                        }
                    }
                    rc_core::SplitLayout::Single => {}
                }
            }
            vec![]
        }
        GestureState::ResizingColumn {
            pane,
            col,
            origin_x,
            initial_width,
        } => {
            let next_w = (initial_width + (position.x - origin_x)).clamp(44.0, 420.0);
            state.config.columns_mut(pane).set_column_width(col, next_w);
            vec![]
        }
        GestureState::DraggingColumn {
            pane,
            col,
            origin_x,
            active,
            ..
        } => {
            let dx = position.x - origin_x;
            let now_active = active || dx.abs() >= DRAG_THRESHOLD_PX;
            // The insertion slot is recomputed on every move: the dragged column
            // is virtually moved by `dx` and inserted before the first column
            // whose center lies to the right of the virtual center.
            let target_slot = if now_active {
                super::layout::column_drop_slot(state, pane, col, dx)
            } else {
                None
            };
            state.gesture = GestureState::DraggingColumn {
                pane,
                col,
                origin_x,
                current_x: position.x,
                active: now_active,
                target_slot,
            };
            vec![]
        }
    }
}

fn handle_gesture_release(
    state: &mut AppState,
    position: Point2,
    button: DragButton,
    modifiers: DragModifiers,
) -> Vec<Effect> {
    // Ignore releases from a different mouse button than the one that started the gesture.
    let expected_button = match &state.gesture {
        GestureState::PressingRow { button: b, .. } | GestureState::Dragging { button: b, .. } => {
            *b
        }
        GestureState::Idle => return vec![],
        _ => DragButton::Left,
    };
    if button != expected_button {
        return vec![];
    }

    let gesture = std::mem::take(&mut state.gesture);
    match gesture {
        GestureState::PressingRow {
            pane,
            index,
            button: DragButton::Left,
            modifiers: start_mods,
            ..
        } => {
            let eff_ctrl = modifiers.ctrl || start_mods.ctrl;
            let eff_shift = modifiers.shift || start_mods.shift;
            apply_row_click(state.pane_mut(pane), index, eff_ctrl, eff_shift);
            vec![]
        }
        GestureState::PressingRow {
            pane,
            index,
            button: DragButton::Right,
            ..
        } => {
            let target_info = state
                .pane(pane)
                .visible_entries()
                .nth(index)
                .map(|e| (e.path.clone(), e.is_dir()));
            if let Some((target, is_dir)) = target_info {
                reduce(
                    state,
                    UiAction::OpenContextMenu {
                        pane,
                        kind: super::modal::ContextMenuKind::Item { target, is_dir },
                        position,
                    },
                )
            } else {
                vec![]
            }
        }
        GestureState::PressingBlank {
            pane,
            modifiers: start_mods,
            ..
        } => {
            state.model.active = pane;
            if !modifiers.ctrl && !modifiers.shift && !start_mods.ctrl && !start_mods.shift {
                state.pane_mut(pane).clear_selection();
            }
            vec![]
        }
        GestureState::Dragging {
            sources,
            hover: Some(target),
            intent,
            ..
        } => match intent {
            DropIntent::Copy(dst) => start_transfer(state, TransferKind::Copy, sources, dst),
            DropIntent::Move(dst) => start_transfer(state, TransferKind::Move, sources, dst),
            DropIntent::ContextMenu(dst) => open_modal(
                state,
                ModalState::RightDragMenu {
                    sources,
                    target_dir: dst,
                    position,
                },
            ),
            DropIntent::Ignored => {
                let _ = target;
                vec![]
            }
        },
        GestureState::DraggingTab {
            source_pane,
            source_index,
            active: false,
            ..
        } => reduce(
            state,
            UiAction::SelectTab {
                pane: source_pane,
                index: source_index,
            },
        ),
        GestureState::DraggingTab {
            source_pane,
            source_index,
            active: true,
            hover_tab: Some((target_pane, target_index)),
            ..
        } => {
            if source_pane == target_pane {
                if source_index == target_index {
                    vec![]
                } else {
                    transfer_tab_between_panes(
                        state,
                        source_pane,
                        source_index,
                        target_pane,
                        target_index,
                        false,
                    )
                }
            } else {
                open_modal(
                    state,
                    ModalState::TabDropMenu {
                        source_pane,
                        source_index,
                        target_pane,
                        target_index,
                        position,
                    },
                )
            }
        }
        GestureState::ResizingSplit { .. } | GestureState::ResizingColumn { .. } => {
            persist_only(state)
        }
        GestureState::DraggingColumn {
            pane,
            col,
            active: true,
            target_slot: Some(slot),
            ..
        } => {
            state.config.columns_mut(pane).move_column(col, slot);
            persist_only(state)
        }
        GestureState::DraggingColumn {
            pane,
            col,
            active: true,
            target_slot: None,
            ..
        } => {
            // The drag never moved far enough to compute a slot: treat it as a
            // plain click on the column header.
            reduce(
                state,
                UiAction::SortBy {
                    pane,
                    field: col.sort_field(),
                },
            )
        }
        GestureState::DraggingColumn {
            pane,
            col,
            active: false,
            ..
        } => {
            // A click (without drag) on a column header sorts by that column.
            reduce(
                state,
                UiAction::SortBy {
                    pane,
                    field: col.sort_field(),
                },
            )
        }
        _ => vec![],
    }
}

fn handle_modal_key(state: &mut AppState, key: ModalKey) -> Vec<Effect> {
    match key {
        ModalKey::Escape => reduce(state, UiAction::CloseModal),
        ModalKey::Enter => match &state.modal {
            // `Enter` reaches this handler only when nothing captured it: a focused
            // `text_input` consumes it (and fires its own `on_submit`), and a focused
            // button consumes it to activate itself. When the user clicked a neutral
            // part of the dialog, `Enter` used to be a no-op ("dead key") — it now
            // submits the dialog like the OK button does.
            ModalState::Rename { .. }
            | ModalState::NewItem { .. }
            | ModalState::AddressBar { .. }
            | ModalState::TabAlias { .. }
            | ModalState::QuickJump { .. }
            | ModalState::Search { .. }
            | ModalState::Hotlist { .. }
            | ModalState::ConfirmDelete { .. }
            | ModalState::ConfirmCloseLockedTab { .. } => submit_modal(state),
            _ => vec![],
        },
        ModalKey::F2 => reduce(state, UiAction::ToggleRenameStemSelection),
        ModalKey::Tab => match &mut state.modal {
            ModalState::QuickJump {
                action_menu_open,
                action_idx,
                hits,
                ..
            } => {
                if !hits.is_empty() {
                    *action_menu_open = !*action_menu_open;
                    *action_idx = 0;
                }
                vec![]
            }
            _ => vec![],
        },
        ModalKey::ArrowUp => match &mut state.modal {
            ModalState::QuickJump {
                hits,
                selected_idx,
                action_menu_open,
                action_idx,
                ..
            } => {
                if *action_menu_open {
                    *action_idx = action_idx.saturating_sub(1);
                } else if !hits.is_empty() {
                    *selected_idx = selected_idx.saturating_sub(1);
                }
                vec![]
            }
            ModalState::Search {
                hits, selected_idx, ..
            } => {
                if !hits.is_empty() {
                    *selected_idx = selected_idx.saturating_sub(1);
                }
                vec![]
            }
            _ => vec![],
        },
        ModalKey::ArrowDown => match &mut state.modal {
            ModalState::QuickJump {
                hits,
                selected_idx,
                action_menu_open,
                action_idx,
                ..
            } => {
                if *action_menu_open {
                    *action_idx = (*action_idx + 1).min(6);
                } else if !hits.is_empty() {
                    let cap = hits.len().min(120).saturating_sub(1);
                    *selected_idx = (*selected_idx + 1).min(cap);
                }
                vec![]
            }
            ModalState::Search {
                hits, selected_idx, ..
            } => {
                if !hits.is_empty() {
                    let cap = hits.len().min(500).saturating_sub(1);
                    *selected_idx = (*selected_idx + 1).min(cap);
                }
                vec![]
            }
            _ => vec![],
        },
        ModalKey::ArrowLeft => match &mut state.modal {
            ModalState::QuickJump {
                action_menu_open,
                action_idx,
                ..
            } if *action_menu_open => {
                *action_idx = action_idx.saturating_sub(1);
                vec![]
            }
            _ => vec![],
        },
        ModalKey::ArrowRight => match &mut state.modal {
            ModalState::QuickJump {
                action_menu_open,
                action_idx,
                ..
            } if *action_menu_open => {
                *action_idx = (*action_idx + 1).min(6);
                vec![]
            }
            _ => vec![],
        },
    }
}

fn sort_drives_entries(state: &mut AppState, pane: PaneId) {
    let drives_snapshot = state.drives.clone();
    let spec = state.pane(pane).sort_spec;
    let p = state.pane_mut(pane);
    let drive_for = |path: &Path| drives_snapshot.iter().find(|d| d.path == path);
    p.entries.sort_by(|a, b| {
        let ord = match spec.field {
            SortField::Size => {
                let fa = drive_for(&a.path).and_then(|d| d.free_bytes).unwrap_or(0);
                let fb = drive_for(&b.path).and_then(|d| d.free_bytes).unwrap_or(0);
                fa.cmp(&fb)
            }
            SortField::Type => {
                let ka = drive_for(&a.path)
                    .map(|d| d.kind)
                    .unwrap_or(DriveKind::Unknown);
                let kb = drive_for(&b.path)
                    .map(|d| d.kind)
                    .unwrap_or(DriveKind::Unknown);
                format!("{ka:?}").cmp(&format!("{kb:?}"))
            }
            _ => rc_core::natural_pinyin_cmp(&a.name, &b.name),
        };
        if spec.direction == SortDirection::Desc {
            ord.reverse()
        } else {
            ord
        }
    });
    p.rebuild_visible_indices();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::StateInit;
    use rc_core::{HotlistConfig, KeymapConfig, PersistedTabs, PortablePaths, TabLockMode};

    fn state_at(dir: &str) -> AppState {
        let root = PathBuf::from(dir);
        AppState::new(StateInit {
            config: AppConfig::default(),
            paths: PortablePaths::resolve(&root.join("rc"), Some(root.join("cfg"))),
            hotlist: HotlistConfig::default(),
            keymap: KeymapConfig::default(),
            tabs: PersistedTabs::default(),
            initial_left: Some(root.clone()),
            initial_right: Some(root),
            initial_select: false,
            persist_enabled: false,
        })
    }

    fn entry(dir: &str, name: &str, kind: EntryKind) -> FileEntry {
        FileEntry {
            name: name.into(),
            stem: name.into(),
            extension: String::new(),
            path: PathBuf::from(dir).join(name),
            kind,
            size: 0,
            modified: None,
            created: None,
            accessed: None,
            unix_mode: None,
            flags: FileFlags::empty(),
        }
    }

    fn load(state: &mut AppState, pane: PaneId, entries: Vec<FileEntry>) {
        let effects = reduce(state, UiAction::Refresh(pane));
        let Effect::LoadDir {
            generation, path, ..
        } = effects[0].clone()
        else {
            panic!("expected LoadDir");
        };
        apply(
            state,
            BackendEvent::DirLoaded {
                pane,
                generation,
                path,
                result: Ok(entries),
            },
        );
    }

    #[test]
    fn boot_loads_both_panes_and_drives() {
        let mut s = state_at("/tmp");
        let effects = boot(&mut s);
        assert!(effects.iter().any(|e| matches!(
            e,
            Effect::LoadDir {
                pane: PaneId::Left,
                ..
            }
        )));
        assert!(effects.iter().any(|e| matches!(
            e,
            Effect::LoadDir {
                pane: PaneId::Right,
                ..
            }
        )));
        assert!(effects.iter().any(|e| matches!(e, Effect::LoadDrives)));
    }

    #[test]
    fn stale_dir_result_is_ignored() {
        let mut s = state_at("/tmp");
        let first = reduce(&mut s, UiAction::Refresh(PaneId::Left));
        let _second = reduce(&mut s, UiAction::Refresh(PaneId::Left));
        let Effect::LoadDir {
            generation, path, ..
        } = first[0].clone()
        else {
            panic!()
        };
        apply(
            &mut s,
            BackendEvent::DirLoaded {
                pane: PaneId::Left,
                generation,
                path,
                result: Ok(vec![entry("/tmp", "a", EntryKind::File)]),
            },
        );
        assert!(s.pane(PaneId::Left).entries.is_empty());
        assert!(s.pane(PaneId::Left).is_loading);
    }

    #[test]
    fn failed_load_clears_old_entries() {
        let mut s = state_at("/tmp");
        load(
            &mut s,
            PaneId::Left,
            vec![entry("/tmp", "a", EntryKind::File)],
        );
        assert_eq!(s.pane(PaneId::Left).visible_len(), 1);
        let effects = reduce(&mut s, UiAction::Refresh(PaneId::Left));
        let Effect::LoadDir {
            generation, path, ..
        } = effects[0].clone()
        else {
            panic!()
        };
        apply(
            &mut s,
            BackendEvent::DirLoaded {
                pane: PaneId::Left,
                generation,
                path,
                result: Err("denied".into()),
            },
        );
        assert_eq!(s.pane(PaneId::Left).visible_len(), 0);
        assert_eq!(s.pane(PaneId::Left).last_error.as_deref(), Some("denied"));
    }

    #[test]
    fn opening_dir_navigates_and_file_opens_externally() {
        let mut s = state_at("/tmp");
        load(
            &mut s,
            PaneId::Left,
            vec![
                entry("/tmp", "sub", EntryKind::Dir),
                entry("/tmp", "f.txt", EntryKind::File),
            ],
        );
        let dir_idx = s
            .pane(PaneId::Left)
            .visible_entries()
            .position(|e| e.name == "sub")
            .unwrap();
        let file_idx = 1 - dir_idx;

        let effects = reduce(
            &mut s,
            UiAction::OpenEntry {
                pane: PaneId::Left,
                index: file_idx,
            },
        );
        assert!(matches!(effects[0], Effect::OpenWithSystem(_)));

        let effects = reduce(
            &mut s,
            UiAction::OpenEntry {
                pane: PaneId::Left,
                index: dir_idx,
            },
        );
        assert!(matches!(effects[0], Effect::LoadDir { .. }));
        assert_eq!(
            s.pane(PaneId::Left).current_path(),
            &VfsPath::Local(PathBuf::from("/tmp/sub"))
        );
    }

    #[test]
    fn replacing_search_modal_cancels_search_worker() {
        let mut s = state_at("/tmp");
        reduce(&mut s, UiAction::OpenSearch);
        reduce(&mut s, UiAction::SetSearchName("foo".into()));
        reduce(&mut s, UiAction::StartSearch);
        let effects = reduce(&mut s, UiAction::OpenAbout { tab: 0 });
        assert!(effects
            .iter()
            .any(|e| matches!(e, Effect::CancelWorker(WorkerKey::Search))));
        assert!(matches!(s.modal, ModalState::About { active_tab: 0 }));
    }

    #[test]
    fn conflict_modal_cannot_be_dismissed_by_escape_or_close() {
        let mut s = state_at("/tmp");
        let (tx, _rx) = flume::bounded(1);
        s.modal = ModalState::Conflict {
            info: rc_core::ConflictInfo {
                job_id: 1,
                source: PathBuf::from("/a"),
                destination: PathBuf::from("/b"),
                src_size: 10,
                dst_size: 20,
                src_modified: None,
                dst_modified: None,
            },
            respond: tx,
            apply_to_all: false,
        };
        let eff = reduce(&mut s, UiAction::ModalKey(ModalKey::Escape));
        assert!(eff.is_empty());
        assert!(matches!(s.modal, ModalState::Conflict { .. }));
    }

    #[test]
    fn transfer_queue_drains_on_terminal_event() {
        let mut s = state_at("/tmp");
        let e1 = reduce(
            &mut s,
            UiAction::StartTransfer {
                kind: TransferKind::Copy,
                sources: vec![PathBuf::from("/a")],
                dst_dir: PathBuf::from("/dst"),
            },
        );
        assert!(matches!(e1[0], Effect::StartTransfer { job_id: 1, .. }));

        let e2 = reduce(
            &mut s,
            UiAction::StartTransfer {
                kind: TransferKind::Move,
                sources: vec![PathBuf::from("/b")],
                dst_dir: PathBuf::from("/dst"),
            },
        );
        assert_eq!(s.transfer.queue.len(), 1);
        assert!(!e2.iter().any(|e| matches!(e, Effect::StartTransfer { .. })));

        let fin = apply(
            &mut s,
            BackendEvent::Transfer {
                job_id: 1,
                event: TransferEventMsg::Finished(rc_core::TransferProgress {
                    job_id: 1,
                    kind: TransferKind::Copy,
                    status: TransferStatus::Completed,
                    current_file: None,
                    bytes_done: 10,
                    bytes_total: 10,
                    files_done: 1,
                    files_total: 1,
                    bytes_per_sec: 10,
                    error: None,
                }),
            },
        );
        assert!(s.transfer.queue.is_empty());
        assert!(fin
            .iter()
            .any(|e| matches!(e, Effect::StartTransfer { job_id: 2, .. })));
    }

    #[test]
    fn locked_tab_asks_confirmation_before_closing() {
        let mut s = state_at("/tmp");
        reduce(&mut s, UiAction::NewTab(PaneId::Left));
        reduce(
            &mut s,
            UiAction::SetTabLockMode {
                pane: PaneId::Left,
                index: 1,
                mode: TabLockMode::Locked,
            },
        );
        reduce(
            &mut s,
            UiAction::RequestCloseTab {
                pane: PaneId::Left,
                index: 1,
            },
        );
        let tab_id = s.pane(PaneId::Left).tabs.tabs()[1].id;
        assert!(matches!(s.modal, ModalState::ConfirmCloseLockedTab { .. }));
        reduce(
            &mut s,
            UiAction::ForceCloseTabById {
                pane: PaneId::Left,
                tab_id,
            },
        );
        assert_eq!(s.pane(PaneId::Left).tabs.tabs().len(), 1);
        assert!(!s.modal.is_open());
    }

    #[test]
    fn window_unfocus_resets_stuck_gesture() {
        let mut s = state_at("/tmp");
        s.gesture = GestureState::Dragging {
            source_pane: PaneId::Left,
            sources: vec![PathBuf::from("/a")],
            button: DragButton::Left,
            origin: Point2::new(0.0, 0.0),
            current: Point2::new(50.0, 50.0),
            hover: None,
            intent: DropIntent::Ignored,
        };
        reduce(&mut s, UiAction::WindowUnfocused);
        assert!(s.gesture.is_idle());
    }

    #[test]
    fn menu_invoke_closes_context_menu_before_action() {
        let mut s = state_at("/tmp");
        reduce(
            &mut s,
            UiAction::OpenContextMenu {
                pane: PaneId::Left,
                kind: super::super::modal::ContextMenuKind::BlankArea,
                position: Point2::new(100.0, 100.0),
            },
        );
        assert!(s.modal.is_menu());
        let eff = reduce(
            &mut s,
            UiAction::MenuInvoke(Box::new(UiAction::Refresh(PaneId::Left))),
        );
        assert!(!s.modal.is_open());
        assert!(eff.iter().any(|e| matches!(e, Effect::LoadDir { .. })));
    }

    #[test]
    fn cross_pane_drag_copies_by_default_and_shift_moves() {
        let mut s = state_at("/left");
        s.model
            .right
            .tabs
            .navigate(VfsPath::Local(PathBuf::from("/right")));
        load(
            &mut s,
            PaneId::Left,
            vec![entry("/left", "doc.txt", EntryKind::File)],
        );

        let no_mods = DragModifiers {
            shift: false,
            ctrl: false,
        };
        let shift_mods = DragModifiers {
            shift: true,
            ctrl: false,
        };

        // Press and drag past threshold -> Dragging
        reduce(
            &mut s,
            UiAction::GesturePressRow {
                pane: PaneId::Left,
                index: 0,
                origin: Point2::new(10.0, 10.0),
                button: DragButton::Left,
                modifiers: no_mods,
            },
        );
        reduce(
            &mut s,
            UiAction::GestureMove {
                position: Point2::new(200.0, 10.0),
                content_y: None,
                modifiers: no_mods,
            },
        );
        assert!(matches!(s.gesture, GestureState::Dragging { .. }));

        // Hover opposite pane blank -> Copy by default
        reduce(
            &mut s,
            UiAction::GestureHoverDrop {
                target: Some(DropTarget::PaneBlank {
                    pane: PaneId::Right,
                    target_dir: PathBuf::from("/right"),
                }),
                modifiers: no_mods,
            },
        );
        let eff = reduce(
            &mut s,
            UiAction::GestureRelease {
                position: Point2::new(800.0, 200.0),
                button: DragButton::Left,
                modifiers: no_mods,
            },
        );
        assert!(eff.iter().any(|e| matches!(
            e,
            Effect::StartTransfer {
                kind: TransferKind::Copy,
                ..
            }
        )));

        // Reset active transfer and test Shift = Move
        s.transfer.active = None;
        reduce(
            &mut s,
            UiAction::GesturePressRow {
                pane: PaneId::Left,
                index: 0,
                origin: Point2::new(10.0, 10.0),
                button: DragButton::Left,
                modifiers: shift_mods,
            },
        );
        reduce(
            &mut s,
            UiAction::GestureMove {
                position: Point2::new(200.0, 10.0),
                content_y: None,
                modifiers: shift_mods,
            },
        );
        reduce(
            &mut s,
            UiAction::GestureHoverDrop {
                target: Some(DropTarget::PaneBlank {
                    pane: PaneId::Right,
                    target_dir: PathBuf::from("/right"),
                }),
                modifiers: shift_mods,
            },
        );
        let eff = reduce(
            &mut s,
            UiAction::GestureRelease {
                position: Point2::new(800.0, 200.0),
                button: DragButton::Left,
                modifiers: shift_mods,
            },
        );
        assert!(eff.iter().any(|e| matches!(
            e,
            Effect::StartTransfer {
                kind: TransferKind::Move,
                ..
            }
        )));
    }

    #[test]
    fn quick_filter_toggle_and_clear_visibility() {
        let mut s = state_at("/tmp");
        assert!(!s.is_quick_filter_visible(PaneId::Left));
        let eff = reduce(&mut s, UiAction::FocusQuickFilter);
        assert!(s.is_quick_filter_visible(PaneId::Left));
        assert!(eff.iter().any(|e| matches!(
            e,
            Effect::Ui(UiEffect::Focus(ModalFocusTarget::QuickFilterInput))
        )));
        reduce(&mut s, UiAction::ClearQuickFilter(PaneId::Left));
        assert!(!s.is_quick_filter_visible(PaneId::Left));
    }

    #[test]
    fn marquee_blank_drag_selects_intersecting_rows() {
        let mut s = state_at("/tmp");
        s.config.row_height = 24.0;
        load(
            &mut s,
            PaneId::Left,
            vec![
                entry("/tmp", "a.txt", EntryKind::File),
                entry("/tmp", "b.txt", EntryKind::File),
                entry("/tmp", "c.txt", EntryKind::File),
            ],
        );
        let no_mods = DragModifiers::default();
        reduce(
            &mut s,
            UiAction::GesturePressBlank {
                pane: PaneId::Left,
                origin: Point2::new(20.0, 120.0),
                origin_content_y: 5.0,
                modifiers: no_mods,
            },
        );
        reduce(
            &mut s,
            UiAction::GestureMove {
                position: Point2::new(20.0, 160.0),
                content_y: Some(40.0),
                modifiers: no_mods,
            },
        );
        assert!(matches!(s.gesture, GestureState::Marquee { .. }));
        assert_eq!(s.pane(PaneId::Left).selected_paths.len(), 2);
        reduce(
            &mut s,
            UiAction::GestureRelease {
                position: Point2::new(20.0, 160.0),
                button: DragButton::Left,
                modifiers: no_mods,
            },
        );
        assert!(s.gesture.is_idle());
        assert_eq!(s.pane(PaneId::Left).selected_paths.len(), 2);
    }

    #[test]
    fn simple_row_press_release_selects_cursor_without_transfer() {
        let mut s = state_at("/tmp");
        load(
            &mut s,
            PaneId::Left,
            vec![
                entry("/tmp", "a.txt", EntryKind::File),
                entry("/tmp", "b.txt", EntryKind::File),
            ],
        );
        let no_mods = DragModifiers::default();
        reduce(
            &mut s,
            UiAction::GesturePressRow {
                pane: PaneId::Left,
                index: 1,
                origin: Point2::new(10.0, 40.0),
                button: DragButton::Left,
                modifiers: no_mods,
            },
        );
        let eff = reduce(
            &mut s,
            UiAction::GestureRelease {
                position: Point2::new(11.0, 41.0),
                button: DragButton::Left,
                modifiers: no_mods,
            },
        );
        assert!(eff.is_empty());
        assert_eq!(s.pane(PaneId::Left).cursor_index, 1);
    }
}
