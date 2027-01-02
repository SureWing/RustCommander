use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use rc_vfs::{split_name_ext, FileEntry, VfsPath};

use crate::config::{Locale, SplitLayout};
use crate::i18n::{t, TextKey};
use crate::sort_filter::{sort_entries_with_sizes, QuickFilter, SortSpec};
use crate::tabs::{PaneTabManager, TabId};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaneId {
    Left,
    Right,
}

impl PaneId {
    pub fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropTargetKind {
    EmptyArea,
    Subfolder(PathBuf),
    TabHeader(TabId),
    Breadcrumb(PathBuf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DragModifiers {
    pub shift: bool,
    pub ctrl: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragButton {
    Left,
    Right,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DropIntent {
    Copy(PathBuf),
    Move(PathBuf),
    ContextMenu(PathBuf),
    Ignored,
}

/// Resolve the confirmed drag-and-drop semantics:
/// - Right-drag -> always ContextMenu
/// - Same-pane onto subfolder -> Move by default (`Ctrl` -> Copy)
/// - Same-pane onto empty area -> Ignored
/// - Cross-pane -> Copy by default (`Shift` -> Move)
pub fn resolve_drop_intent(
    source_pane: PaneId,
    target_pane: PaneId,
    target_dir: PathBuf,
    target_kind: &DropTargetKind,
    button: DragButton,
    mods: DragModifiers,
) -> DropIntent {
    if source_pane == target_pane && matches!(target_kind, DropTargetKind::EmptyArea) {
        return DropIntent::Ignored;
    }
    if button == DragButton::Right {
        return DropIntent::ContextMenu(target_dir);
    }
    if source_pane == target_pane {
        if mods.ctrl {
            DropIntent::Copy(target_dir)
        } else {
            DropIntent::Move(target_dir)
        }
    } else if mods.shift {
        DropIntent::Move(target_dir)
    } else {
        DropIntent::Copy(target_dir)
    }
}

/// Generate a collision-free same-directory copy name (`foo - 副本.txt` / `foo - Copy.txt`).
pub fn generate_copy_name(dir: &Path, original_name: &str, is_dir: bool, locale: Locale) -> String {
    let suffix = t(locale, TextKey::CopySuffix);
    let (stem, ext) = split_name_ext(original_name, is_dir);
    let fmt_candidate = |n: usize| -> String {
        let base = if n == 1 {
            format!("{stem} - {suffix}")
        } else {
            format!("{stem} - {suffix} ({n})")
        };
        if ext.is_empty() {
            base
        } else {
            format!("{base}.{ext}")
        }
    };

    for n in 1..=10_000 {
        let candidate = fmt_candidate(n);
        let full = dir.join(&candidate);
        if std::fs::symlink_metadata(rc_vfs::normalize_long_path(&full)).is_err() {
            return candidate;
        }
    }
    fmt_candidate(10_001)
}

#[derive(Debug, Clone)]
pub struct PaneState {
    pub tabs: PaneTabManager,
    pub entries: Vec<FileEntry>,
    pub visible_indices: Vec<usize>,
    /// Keyboard cursor row within `visible_indices` (separated from `selected_paths`).
    pub cursor_index: usize,
    pub selection_anchor: Option<usize>,
    pub selected_paths: HashSet<PathBuf>,
    pub sort_spec: SortSpec,
    pub show_hidden: bool,
    pub folder_sizes: HashMap<PathBuf, u64>,
    pub pending_cursor_name: Option<String>,
    pub is_loading: bool,
    pub last_error: Option<String>,
}

impl PaneState {
    pub fn new(tabs: PaneTabManager, sort_spec: SortSpec, show_hidden: bool) -> Self {
        Self {
            tabs,
            entries: Vec::new(),
            visible_indices: Vec::new(),
            cursor_index: 0,
            selection_anchor: None,
            selected_paths: HashSet::new(),
            sort_spec,
            show_hidden,
            folder_sizes: HashMap::new(),
            pending_cursor_name: None,
            is_loading: false,
            last_error: None,
        }
    }

    pub fn current_path(&self) -> &VfsPath {
        &self.tabs.active_tab().current_path
    }

    pub fn set_entries(&mut self, entries: Vec<FileEntry>) {
        self.set_entries_with_locale(entries, Locale::ZhCn);
    }

    pub fn set_entries_with_locale(&mut self, mut entries: Vec<FileEntry>, locale: Locale) {
        let current_path = self.cursor_entry().map(|e| e.path.clone());
        let current_name = self.cursor_entry().map(|e| e.name.clone());
        sort_entries_with_sizes(&mut entries, &self.sort_spec, &self.folder_sizes, locale);
        self.entries = entries;
        if self.selected_paths.len() > 8 {
            let valid: HashSet<&Path> = self.entries.iter().map(|e| e.path.as_path()).collect();
            self.selected_paths.retain(|p| valid.contains(p.as_path()));
        } else {
            self.selected_paths
                .retain(|p| self.entries.iter().any(|e| &e.path == p));
        }
        self.selection_anchor = None;
        self.rebuild_visible_indices();

        if let Some(target_name) = self.pending_cursor_name.take() {
            if let Some(pos) = self
                .visible_indices
                .iter()
                .position(|&idx| self.entries[idx].name == target_name)
            {
                self.cursor_index = pos;
                return;
            }
        }
        if let Some(target_path) = current_path {
            if let Some(pos) = self
                .visible_indices
                .iter()
                .position(|&idx| self.entries[idx].path == target_path)
            {
                self.cursor_index = pos;
                return;
            }
        }
        if let Some(target_name) = current_name {
            if let Some(pos) = self
                .visible_indices
                .iter()
                .position(|&idx| self.entries[idx].name == target_name)
            {
                self.cursor_index = pos;
                return;
            }
        }
        if self.visible_indices.is_empty() {
            self.cursor_index = 0;
        } else {
            self.cursor_index = self.cursor_index.min(self.visible_indices.len() - 1);
        }
    }

    pub fn quick_filter(&self) -> &str {
        &self.tabs.active_tab().quick_filter
    }

    pub fn set_quick_filter(&mut self, query: String) {
        self.tabs.active_tab_mut().quick_filter = query;
        self.selection_anchor = None;
        self.rebuild_visible_indices();
        self.cursor_index = 0;
    }

    pub fn clear_quick_filter(&mut self) {
        self.tabs.active_tab_mut().quick_filter.clear();
        self.selection_anchor = None;
        self.rebuild_visible_indices();
    }

    pub fn resort(&mut self, sort_spec: SortSpec) {
        self.resort_with_locale(sort_spec, Locale::ZhCn);
    }

    pub fn resort_with_locale(&mut self, sort_spec: SortSpec, locale: Locale) {
        self.sort_spec = sort_spec;
        let current_path = self.cursor_entry().map(|e| e.path.clone());
        let current_name = self.cursor_entry().map(|e| e.name.clone());
        sort_entries_with_sizes(
            &mut self.entries,
            &self.sort_spec,
            &self.folder_sizes,
            locale,
        );
        self.selection_anchor = None;
        self.rebuild_visible_indices();
        if let Some(target_path) = current_path {
            if let Some(pos) = self
                .visible_indices
                .iter()
                .position(|&idx| self.entries[idx].path == target_path)
            {
                self.cursor_index = pos;
                return;
            }
        }
        if let Some(name) = current_name {
            if let Some(pos) = self
                .visible_indices
                .iter()
                .position(|&idx| self.entries[idx].name == name)
            {
                self.cursor_index = pos;
            }
        }
    }

    pub fn rebuild_visible_indices(&mut self) {
        let qf = self.tabs.active_tab().quick_filter.clone();
        self.visible_indices = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                (self.show_hidden || !e.is_hidden()) && QuickFilter::matches(&e.name, &qf)
            })
            .map(|(i, _)| i)
            .collect();
    }

    pub fn visible_entries(&self) -> impl Iterator<Item = &FileEntry> {
        self.visible_indices.iter().map(|&idx| &self.entries[idx])
    }

    pub fn visible_len(&self) -> usize {
        self.visible_indices.len()
    }

    pub fn cursor_entry(&self) -> Option<&FileEntry> {
        let &raw_idx = self.visible_indices.get(self.cursor_index)?;
        self.entries.get(raw_idx)
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.visible_indices.is_empty() {
            self.cursor_index = 0;
            return;
        }
        let max = (self.visible_indices.len() - 1) as isize;
        self.cursor_index = (self.cursor_index as isize)
            .saturating_add(delta)
            .clamp(0, max) as usize;
    }

    /// Spacebar behavior: toggle selection on cursor item and advance cursor (returns toggled dir if size needed).
    pub fn toggle_select_and_advance(&mut self) -> Option<PathBuf> {
        let entry = self.cursor_entry()?.clone();
        let dir_to_measure = if self.selected_paths.contains(&entry.path) {
            self.selected_paths.remove(&entry.path);
            None
        } else {
            self.selected_paths.insert(entry.path.clone());
            if entry.is_dir() {
                Some(entry.path.clone())
            } else {
                None
            }
        };
        self.move_cursor(1);
        dir_to_measure
    }

    pub fn clear_selection(&mut self) {
        self.selection_anchor = None;
        self.selected_paths.clear();
    }

    pub fn select_range_to(&mut self, target_idx: usize, keep_existing: bool) {
        if self.visible_indices.is_empty() {
            return;
        }
        let max_idx = self.visible_indices.len() - 1;
        let target = target_idx.min(max_idx);
        let anchor = self
            .selection_anchor
            .unwrap_or(self.cursor_index)
            .min(max_idx);
        self.selection_anchor = Some(anchor);
        if !keep_existing {
            self.selected_paths.clear();
        }
        let (lo, hi) = (anchor.min(target), anchor.max(target));
        for i in lo..=hi {
            self.selected_paths
                .insert(self.entries[self.visible_indices[i]].path.clone());
        }
        self.cursor_index = target;
    }

    pub fn shift_move_cursor(&mut self, delta: isize) {
        if self.visible_indices.is_empty() {
            return;
        }
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(self.cursor_index);
        }
        let max = (self.visible_indices.len() - 1) as isize;
        let target = (self.cursor_index as isize)
            .saturating_add(delta)
            .clamp(0, max) as usize;
        self.select_range_to(target, false);
    }

    pub fn selected_stats(&self) -> (usize, u64) {
        let mut count = 0usize;
        let mut total_bytes = 0u64;
        for entry in self.visible_entries() {
            if self.selected_paths.contains(&entry.path) {
                count += 1;
                let item_bytes = if entry.is_dir() {
                    self.folder_sizes.get(&entry.path).copied().unwrap_or(0)
                } else {
                    entry.size
                };
                total_bytes = total_bytes.saturating_add(item_bytes);
            }
        }
        (count, total_bytes)
    }

    pub fn select_all(&mut self) {
        for &idx in &self.visible_indices {
            self.selected_paths.insert(self.entries[idx].path.clone());
        }
    }

    /// Return explicitly selected paths in visible order (empty when nothing is selected).
    pub fn explicit_selection_in_order(&self) -> Vec<PathBuf> {
        if self.selected_paths.is_empty() {
            return Vec::new();
        }
        self.visible_indices
            .iter()
            .filter_map(|&idx| {
                let p = &self.entries[idx].path;
                self.selected_paths.contains(p).then(|| p.clone())
            })
            .collect()
    }

    /// TC contract: operate on visible checked selection if non-empty, else fall back to cursor item.
    pub fn effective_selection(&self) -> Vec<PathBuf> {
        let visible = self.explicit_selection_in_order();
        if !visible.is_empty() {
            visible
        } else if let Some(entry) = self.cursor_entry() {
            vec![entry.path.clone()]
        } else {
            Vec::new()
        }
    }

    pub fn navigate_up_with_restore(&mut self) -> Option<VfsPath> {
        let (target, child_name) = self.tabs.navigate_up()?;
        self.pending_cursor_name = Some(child_name);
        self.clear_quick_filter();
        self.selection_anchor = None;
        self.selected_paths.clear();
        Some(target)
    }
}

#[derive(Debug, Clone)]
pub struct DualPaneModel {
    pub left: PaneState,
    pub right: PaneState,
    pub active: PaneId,
    pub split: SplitLayout,
}

impl DualPaneModel {
    pub fn new(left: PaneState, right: PaneState, split: SplitLayout) -> Self {
        Self {
            left,
            right,
            active: PaneId::Left,
            split,
        }
    }

    pub fn pane(&self, id: PaneId) -> &PaneState {
        match id {
            PaneId::Left => &self.left,
            PaneId::Right => &self.right,
        }
    }

    pub fn pane_mut(&mut self, id: PaneId) -> &mut PaneState {
        match id {
            PaneId::Left => &mut self.left,
            PaneId::Right => &mut self.right,
        }
    }

    pub fn active_pane(&self) -> &PaneState {
        self.pane(self.active)
    }

    pub fn active_pane_mut(&mut self) -> &mut PaneState {
        self.pane_mut(self.active)
    }

    pub fn opposite_pane(&self) -> &PaneState {
        self.pane(self.active.opposite())
    }

    pub fn switch_active(&mut self) {
        self.active = self.active.opposite();
    }

    pub fn swap_panes(&mut self) {
        std::mem::swap(&mut self.left, &mut self.right);
    }

    pub fn cycle_split(&mut self) {
        self.split = match self.split {
            SplitLayout::Vertical => SplitLayout::Horizontal,
            SplitLayout::Horizontal => SplitLayout::Single,
            SplitLayout::Single => SplitLayout::Vertical,
        };
    }
}

/// Build the clickable breadcrumb segments of a local path.
///
/// On Windows the `Prefix("C:")` + `RootDir("\\")` pair is merged into a single
/// `C:\` segment so clicking the drive root never navigates to the relative
/// path `C:`. Shared by the address bar view and by the drag-and-drop
/// hit-testing so both agree on the segment list.
pub fn breadcrumb_segments(path: &Path) -> Vec<(String, PathBuf)> {
    use std::path::Component;

    let mut segments: Vec<(String, PathBuf)> = Vec::new();
    let mut acc = PathBuf::new();
    let mut comps = path.components().peekable();
    while let Some(comp) = comps.next() {
        match comp {
            Component::Prefix(p) => {
                acc.push(p.as_os_str());
                let mut label = p.as_os_str().to_string_lossy().into_owned();
                if let Some(Component::RootDir) = comps.peek() {
                    if let Some(root) = comps.next() {
                        acc.push(root.as_os_str());
                        label.push_str(&root.as_os_str().to_string_lossy());
                    }
                }
                segments.push((label, acc.clone()));
            }
            other => {
                acc.push(other.as_os_str());
                let label = other.as_os_str().to_string_lossy().into_owned();
                let label = if label.is_empty() { "/".into() } else { label };
                segments.push((label, acc.clone()));
            }
        }
    }
    segments
}

/// Collapse deep breadcrumb segments so the drive/root and trailing current directories remain visible.
///
/// Returns `(ellipsis_jump_path, visible_segments)`: when collapsed, `visible_segments[0]` is the root
/// segment and `visible_segments[1..]` are the trailing segments; `ellipsis_jump_path` points to the
/// parent directory just before the kept tail so clicking `…` navigates up cleanly.
pub fn collapse_breadcrumb_segments(
    segs: &[(String, PathBuf)],
    max_visible: usize,
) -> (Option<PathBuf>, Vec<(String, PathBuf)>) {
    if max_visible == 0 || segs.len() <= max_visible {
        return (None, segs.to_vec());
    }
    if max_visible == 1 {
        let last = segs.last().unwrap().clone();
        let jump = segs.get(segs.len() - 2).map(|s| s.1.clone());
        return (jump, vec![last]);
    }
    let tail_count = max_visible.saturating_sub(1);
    let tail_start = segs.len().saturating_sub(tail_count);
    if tail_start <= 1 {
        return (None, segs.to_vec());
    }
    let jump_path = segs[tail_start - 1].1.clone();
    let mut visible = Vec::with_capacity(1 + tail_count);
    visible.push(segs[0].clone());
    visible.extend_from_slice(&segs[tail_start..]);
    (Some(jump_path), visible)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rc_vfs::{EntryKind, FileFlags};

    fn entry(name: &str, dir: bool) -> FileEntry {
        FileEntry {
            name: name.into(),
            stem: name.into(),
            extension: String::new(),
            path: PathBuf::from(format!("/root/{name}")),
            kind: if dir { EntryKind::Dir } else { EntryKind::File },
            size: 10,
            modified: None,
            created: None,
            accessed: None,
            unix_mode: None,
            flags: FileFlags::empty(),
        }
    }

    #[test]
    fn drag_intent_matrix_matches_spec() {
        let dst = PathBuf::from("/dst");
        // Cross-pane default Copy, Shift -> Move
        assert_eq!(
            resolve_drop_intent(
                PaneId::Left,
                PaneId::Right,
                dst.clone(),
                &DropTargetKind::EmptyArea,
                DragButton::Left,
                DragModifiers::default(),
            ),
            DropIntent::Copy(dst.clone())
        );
        assert_eq!(
            resolve_drop_intent(
                PaneId::Left,
                PaneId::Right,
                dst.clone(),
                &DropTargetKind::EmptyArea,
                DragButton::Left,
                DragModifiers {
                    shift: true,
                    ctrl: false,
                },
            ),
            DropIntent::Move(dst.clone())
        );
        // Same-pane onto subfolder default Move, Ctrl -> Copy
        let sub = DropTargetKind::Subfolder(dst.clone());
        assert_eq!(
            resolve_drop_intent(
                PaneId::Left,
                PaneId::Left,
                dst.clone(),
                &sub,
                DragButton::Left,
                DragModifiers::default(),
            ),
            DropIntent::Move(dst.clone())
        );
        assert_eq!(
            resolve_drop_intent(
                PaneId::Left,
                PaneId::Left,
                dst.clone(),
                &sub,
                DragButton::Left,
                DragModifiers {
                    shift: false,
                    ctrl: true,
                },
            ),
            DropIntent::Copy(dst.clone())
        );
        // Same-pane empty ignored, right-drag -> ContextMenu
        assert_eq!(
            resolve_drop_intent(
                PaneId::Left,
                PaneId::Left,
                dst.clone(),
                &DropTargetKind::EmptyArea,
                DragButton::Left,
                DragModifiers::default(),
            ),
            DropIntent::Ignored
        );
        assert_eq!(
            resolve_drop_intent(
                PaneId::Left,
                PaneId::Right,
                dst.clone(),
                &sub,
                DragButton::Right,
                DragModifiers::default(),
            ),
            DropIntent::ContextMenu(dst)
        );
    }

    #[test]
    fn smart_cursor_restore_and_selection_separation() {
        let mut pane = PaneState::new(
            PaneTabManager::new(VfsPath::Local("/a/b/c".into())),
            SortSpec::default(),
            false,
        );
        let parent = pane.navigate_up_with_restore();
        assert_eq!(parent, Some(VfsPath::Local("/a/b".into())));
        pane.set_entries(vec![entry("a", true), entry("c", true), entry("d", true)]);
        assert_eq!(pane.cursor_entry().unwrap().name, "c");

        // Moving cursor does not affect selected_paths; Space toggles & advances.
        let measured = pane.toggle_select_and_advance();
        assert_eq!(measured, Some(PathBuf::from("/root/c")));
        assert_eq!(pane.cursor_entry().unwrap().name, "d");
        assert_eq!(pane.effective_selection(), vec![PathBuf::from("/root/c")]);
    }

    #[test]
    fn copy_name_avoids_collisions() {
        let dir = tempfile::tempdir().unwrap();
        let first = generate_copy_name(dir.path(), "note.txt", false, Locale::ZhCn);
        assert_eq!(first, "note - 副本.txt");
        std::fs::write(dir.path().join(&first), b"x").unwrap();
        let second = generate_copy_name(dir.path(), "note.txt", false, Locale::ZhCn);
        assert_eq!(second, "note - 副本 (2).txt");
        assert_eq!(
            generate_copy_name(dir.path(), "note.txt", false, Locale::EnUs),
            "note - Copy.txt"
        );
    }

    #[test]
    fn range_selection_shift_move_and_stats() {
        let mut pane = PaneState::new(
            PaneTabManager::new(VfsPath::Local("/root".into())),
            SortSpec::default(),
            false,
        );
        pane.set_entries(vec![
            entry("a", false),
            entry("b", false),
            entry("c", true),
            entry("d", false),
        ]);
        pane.folder_sizes.insert(PathBuf::from("/root/c"), 100);
        // Order: dir "c" first, then files "a", "b", "d".
        pane.cursor_index = 1; // "a"
        pane.shift_move_cursor(2); // selects a, b, d
        assert_eq!(pane.cursor_index, 3);
        assert_eq!(pane.selected_paths.len(), 3);
        assert_eq!(pane.selected_stats(), (3, 30));

        // Extend with keep_existing starting from anchor (1) to index 0 ("c")
        pane.select_range_to(0, true);
        assert_eq!(pane.selected_stats(), (4, 130));
        assert_eq!(pane.cursor_index, 0);

        // Replace range without keep_existing (anchor 1 -> target 0: "c", "a")
        pane.select_range_to(0, false);
        assert_eq!(pane.selected_stats(), (2, 110));
    }

    #[test]
    fn swap_panes_exchanges_left_and_right() {
        let left = PaneState::new(
            PaneTabManager::new(VfsPath::Local("/left".into())),
            SortSpec::default(),
            false,
        );
        let right = PaneState::new(
            PaneTabManager::new(VfsPath::Local("/right".into())),
            SortSpec::default(),
            false,
        );
        let mut model = DualPaneModel::new(left, right, SplitLayout::Vertical);
        model.swap_panes();
        assert_eq!(model.left.current_path(), &VfsPath::Local("/right".into()));
        assert_eq!(model.right.current_path(), &VfsPath::Local("/left".into()));
    }

    #[test]
    fn collapse_breadcrumb_keeps_root_and_tail() {
        let mk = |parts: &[&str]| -> Vec<(String, PathBuf)> {
            parts
                .iter()
                .enumerate()
                .map(|(i, name)| {
                    let path = parts[..=i].iter().collect::<PathBuf>();
                    ((*name).to_string(), path)
                })
                .collect()
        };

        let short = mk(&["/", "a", "b"]);
        let (jump, vis) = collapse_breadcrumb_segments(&short, 4);
        assert!(jump.is_none());
        assert_eq!(vis.len(), 3);

        let deep = mk(&["/", "a", "b", "c", "d", "e"]);
        let (jump, vis) = collapse_breadcrumb_segments(&deep, 4);
        assert_eq!(jump, Some(PathBuf::from("/a/b")));
        assert_eq!(
            vis.iter().map(|(s, _)| s.as_str()).collect::<Vec<_>>(),
            vec!["/", "c", "d", "e"]
        );
    }

    #[test]
    fn quick_filter_is_scoped_per_tab() {
        let mut pane = PaneState::new(
            PaneTabManager::new(VfsPath::Local("/root".into())),
            SortSpec::default(),
            false,
        );
        pane.set_entries(vec![
            entry("中国体育排名.txt", false),
            entry("中国运动项目.txt", false),
        ]);
        pane.set_quick_filter("中国 排名".into());
        assert_eq!(pane.visible_len(), 1);

        // Switching to a second tab leaves that tab unfiltered.
        pane.tabs.open_tab(VfsPath::Local("/other".into()), true);
        assert_eq!(pane.quick_filter(), "");
        pane.rebuild_visible_indices();
        assert_eq!(pane.visible_len(), 2);

        // Switching back restores the first tab's filter intact.
        pane.tabs.click_tab_header(0);
        assert_eq!(pane.quick_filter(), "中国 排名");
        pane.rebuild_visible_indices();
        assert_eq!(pane.visible_len(), 1);
    }

    #[test]
    fn selected_stats_matches_quick_filter_and_clear_rebuilds() {
        let mut pane = PaneState::new(
            PaneTabManager::new(VfsPath::Local("/root".into())),
            SortSpec::default(),
            false,
        );
        pane.set_entries(vec![entry("alpha.txt", false), entry("beta.txt", false)]);
        pane.select_all();
        assert_eq!(pane.selected_stats(), (2, 20));

        pane.set_quick_filter("alpha".into());
        assert_eq!(pane.selected_stats(), (1, 10));

        pane.clear_quick_filter();
        assert_eq!(pane.visible_len(), 2);
        assert!(pane.selection_anchor.is_none());
        assert_eq!(pane.selected_stats(), (2, 20));
    }

    #[test]
    fn resort_restores_cursor_by_path_for_duplicate_names() {
        let mut e1 = entry("same.txt", false);
        e1.path = PathBuf::from("/dir_a/same.txt");
        e1.size = 10;
        let mut e2 = entry("same.txt", false);
        e2.path = PathBuf::from("/dir_b/same.txt");
        e2.size = 200;

        let mut pane = PaneState::new(
            PaneTabManager::new(VfsPath::VirtualList {
                id: "v".into(),
                title: "v".into(),
            }),
            SortSpec::default(),
            false,
        );
        pane.set_entries(vec![e1, e2.clone()]);
        pane.cursor_index = 1;
        assert_eq!(pane.cursor_entry().unwrap().path, e2.path);

        pane.resort(SortSpec {
            field: crate::sort_filter::SortField::Size,
            direction: crate::sort_filter::SortDirection::Desc,
            dirs_first: true,
        });
        assert_eq!(pane.cursor_entry().unwrap().path, e2.path);
    }
}
