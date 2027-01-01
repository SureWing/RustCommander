//! Pure state transitions. No I/O, no iced. Every function returns the effects it needs.

use rc_core::PaneId;
use rc_vfs::VfsPath;

use super::{AppState, BackendEvent, Effect, ModalState, UiAction, UiEffect};

/// Effects to run right after boot.
pub fn boot(state: &mut AppState) -> Vec<Effect> {
    vec![reload(state, PaneId::Left), reload(state, PaneId::Right)]
}

pub fn reduce(state: &mut AppState, action: UiAction) -> Vec<Effect> {
    let active = state.model.active;
    match action {
        UiAction::ActivatePane(pane) => {
            state.model.active = pane;
            vec![]
        }
        UiAction::SwitchActivePane => {
            state.model.switch_active();
            vec![]
        }
        UiAction::MoveCursor(delta) => {
            state.pane_mut(active).move_cursor(delta);
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::CursorToStart => {
            state.pane_mut(active).cursor_index = 0;
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::CursorToEnd => {
            let pane = state.pane_mut(active);
            pane.cursor_index = pane.visible_len().saturating_sub(1);
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::SetCursor { pane, index } => {
            state.model.active = pane;
            let p = state.pane_mut(pane);
            if index < p.visible_len() {
                p.cursor_index = index;
            }
            vec![]
        }
        UiAction::OpenCursor => open_index(state, active, state.pane(active).cursor_index),
        UiAction::OpenEntry { pane, index } => {
            state.model.active = pane;
            open_index(state, pane, index)
        }
        UiAction::GoUp(pane) => {
            state.model.active = pane;
            match state.pane_mut(pane).navigate_up_with_restore() {
                Some(_) => vec![reload(state, pane)],
                None => vec![],
            }
        }
        UiAction::Refresh(pane) => vec![reload(state, pane)],
        UiAction::ToggleHidden => {
            state.config.show_hidden = !state.config.show_hidden;
            let show = state.config.show_hidden;
            state.model.left.show_hidden = show;
            state.model.right.show_hidden = show;
            // TODO(M4): emit Effect::PersistConfig when persist_enabled.
            vec![reload(state, PaneId::Left), reload(state, PaneId::Right)]
        }
        UiAction::ToggleSelectAndAdvance => {
            state.pane_mut(active).toggle_select_and_advance();
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(active))]
        }
        UiAction::SelectAll => {
            state.pane_mut(active).select_all();
            vec![]
        }
        UiAction::ClearSelection => {
            state.pane_mut(active).clear_selection();
            vec![]
        }
        UiAction::CloseModal => {
            state.modal = ModalState::None;
            vec![]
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
            if !state.generations.is_current(pane, generation)
                || state.pane(pane).current_path() != &path
            {
                return vec![]; // stale answer
            }
            let locale = state.config.locale;
            let p = state.pane_mut(pane);
            p.is_loading = false;
            match result {
                Ok(entries) => {
                    p.last_error = None;
                    p.set_entries_with_locale(entries, locale);
                }
                Err(err) => {
                    // Never keep the previous directory's entries actionable after a failure.
                    p.set_entries_with_locale(Vec::new(), locale);
                    p.last_error = Some(err);
                }
            }
            vec![Effect::Ui(UiEffect::EnsureCursorVisible(pane))]
        }
        BackendEvent::OpenFinished(result) => {
            state.status = result.err();
            vec![]
        }
    }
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
    let p = state.pane_mut(pane);
    p.tabs.navigate(VfsPath::Local(path));
    p.clear_selection();
    p.clear_quick_filter();
    p.selection_anchor = None;
    p.cursor_index = 0;
    vec![reload(state, pane), Effect::Ui(UiEffect::ScrollToTop(pane))]
}

fn reload(state: &mut AppState, pane: PaneId) -> Effect {
    let generation = state.generations.bump(pane);
    let p = state.pane_mut(pane);
    p.is_loading = true;
    Effect::LoadDir {
        pane,
        generation,
        path: p.current_path().clone(),
        include_hidden: p.show_hidden,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::StateInit;
    use rc_core::{AppConfig, PersistedTabs, PortablePaths};
    use rc_vfs::{EntryKind, FileEntry, FileFlags};
    use std::path::PathBuf;

    fn state_at(dir: &str) -> AppState {
        let root = PathBuf::from(dir);
        AppState::new(StateInit {
            config: AppConfig::default(),
            paths: PortablePaths::resolve(&root.join("rc"), Some(root.join("cfg"))),
            tabs: PersistedTabs::default(),
            initial_left: Some(root.clone()),
            initial_right: Some(root),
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
    fn boot_loads_both_panes() {
        let mut s = state_at("/tmp");
        let effects = boot(&mut s);
        assert_eq!(effects.len(), 2);
        assert!(s.pane(PaneId::Left).is_loading);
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
    fn opening_dir_navigates_and_reloads_file_opens_externally() {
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
}
