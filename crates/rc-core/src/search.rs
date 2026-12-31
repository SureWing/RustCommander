use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use flume::Receiver;
use ignore::WalkBuilder;
use rc_vfs::{FileEntry, LocalFs};
use regex::Regex;

use crate::sort_filter::{natural_pinyin_cmp, QuickFilter};

const MAX_CONTENT_SEARCH_BYTES: u64 = 20 * 1024 * 1024;
const MAX_PREVIEW_CHARS: usize = 120;

#[derive(Debug, Clone)]
pub struct SearchQuery {
    pub root: PathBuf,
    pub name_pattern: String,
    pub content_pattern: Option<String>,
    pub use_regex: bool,
    pub case_sensitive: bool,
    pub include_subdirs: bool,
    pub max_results: usize,
}

impl SearchQuery {
    pub fn simple(root: PathBuf, name_pattern: impl Into<String>) -> Self {
        Self {
            root,
            name_pattern: name_pattern.into(),
            content_pattern: None,
            use_regex: false,
            case_sensitive: false,
            include_subdirs: true,
            max_results: 5_000,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SearchHit {
    pub entry: FileEntry,
    pub matched_line: Option<usize>,
    pub matched_preview: Option<String>,
}

#[derive(Debug, Clone)]
pub enum SearchEvent {
    Hit(SearchHit),
    Done { scanned: usize, matched: usize },
    Error(String),
}

pub struct BuiltinSearchEngine;

fn wildcard_to_regex(pattern: &str, case_sensitive: bool) -> Result<Regex, regex::Error> {
    let mut rx = String::with_capacity(pattern.len() + 12);
    rx.push_str(if case_sensitive { "(?s)" } else { "(?si)" });
    rx.push('^');
    for ch in pattern.chars() {
        match ch {
            '*' => rx.push_str(".*"),
            '?' => rx.push('.'),
            other => rx.push_str(&regex::escape(&other.to_string())),
        }
    }
    rx.push('$');
    Regex::new(&rx)
}

impl BuiltinSearchEngine {
    pub fn spawn(query: SearchQuery, cancel: Arc<AtomicBool>) -> Receiver<SearchEvent> {
        let (tx, rx) = flume::unbounded();
        std::thread::spawn(move || {
            let trimmed_name = query.name_pattern.trim().to_string();
            let name_regex = if trimmed_name.is_empty() {
                None
            } else if query.use_regex {
                let pat = if query.case_sensitive {
                    trimmed_name.clone()
                } else {
                    format!("(?i){trimmed_name}")
                };
                match Regex::new(&pat) {
                    Ok(r) => Some(r),
                    Err(e) => {
                        let _ = tx.send(SearchEvent::Error(e.to_string()));
                        return;
                    }
                }
            } else if trimmed_name.contains('*') || trimmed_name.contains('?') {
                match wildcard_to_regex(&trimmed_name, query.case_sensitive) {
                    Ok(r) => Some(r),
                    Err(e) => {
                        let _ = tx.send(SearchEvent::Error(e.to_string()));
                        return;
                    }
                }
            } else {
                None
            };

            let name_needle = if query.case_sensitive {
                trimmed_name.clone()
            } else {
                trimmed_name.to_lowercase()
            };
            let content_needle = query
                .content_pattern
                .as_ref()
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(|s| {
                    if query.case_sensitive {
                        s.to_string()
                    } else {
                        s.to_lowercase()
                    }
                });

            let scanned = Arc::new(AtomicUsize::new(0));
            let matched = Arc::new(AtomicUsize::new(0));
            let max_results = query.max_results.max(1);

            let mut builder = WalkBuilder::new(&query.root);
            builder
                .hidden(false)
                .ignore(false)
                .git_ignore(false)
                .follow_links(false);
            if !query.include_subdirs {
                builder.max_depth(Some(1));
            }

            builder.build_parallel().run(|| {
                let tx = tx.clone();
                let cancel = cancel.clone();
                let scanned = scanned.clone();
                let matched = matched.clone();
                let name_regex = name_regex.clone();
                let name_needle = name_needle.clone();
                let content_needle = content_needle.clone();
                let case_sensitive = query.case_sensitive;

                Box::new(move |result| {
                    if cancel.load(Ordering::Relaxed)
                        || tx.is_disconnected()
                        || matched.load(Ordering::Relaxed) >= max_results
                    {
                        return ignore::WalkState::Quit;
                    }
                    let Ok(dent) = result else {
                        return ignore::WalkState::Continue;
                    };
                    if dent.depth() == 0 {
                        return ignore::WalkState::Continue;
                    }
                    scanned.fetch_add(1, Ordering::Relaxed);
                    let path = dent.path();
                    let name = dent.file_name().to_string_lossy();
                    let name_ok = if let Some(re) = &name_regex {
                        re.is_match(&name)
                    } else if name_needle.is_empty() {
                        true
                    } else if case_sensitive {
                        name.contains(&name_needle)
                    } else {
                        name.to_lowercase().contains(&name_needle)
                            || QuickFilter::matches(&name, &name_needle)
                    };
                    if !name_ok {
                        return ignore::WalkState::Continue;
                    }

                    let (matched_line, matched_preview) = if let Some(needle) = &content_needle {
                        if !dent.file_type().is_some_and(|ft| ft.is_file()) {
                            return ignore::WalkState::Continue;
                        }
                        match find_content_line(path, needle, case_sensitive, &cancel) {
                            Some((line, preview)) => (Some(line), Some(preview)),
                            None => return ignore::WalkState::Continue,
                        }
                    } else {
                        (None, None)
                    };

                    if let Ok(entry) = LocalFs::stat_sync(path) {
                        if matched.fetch_add(1, Ordering::Relaxed) < max_results {
                            let _ = tx.send(SearchEvent::Hit(SearchHit {
                                entry,
                                matched_line,
                                matched_preview,
                            }));
                        }
                    }
                    ignore::WalkState::Continue
                })
            });

            if !cancel.load(Ordering::Relaxed) && !tx.is_disconnected() {
                let _ = tx.send(SearchEvent::Done {
                    scanned: scanned.load(Ordering::Relaxed),
                    matched: matched.load(Ordering::Relaxed).min(max_results),
                });
            }
        });
        rx
    }
}

fn truncate_preview(line: &str) -> String {
    let trimmed = line.trim();
    if trimmed.chars().count() <= MAX_PREVIEW_CHARS {
        trimmed.to_string()
    } else {
        let mut out: String = trimmed.chars().take(MAX_PREVIEW_CHARS).collect();
        out.push('…');
        out
    }
}

fn find_content_line(
    path: &std::path::Path,
    needle: &str,
    case_sensitive: bool,
    cancel: &AtomicBool,
) -> Option<(usize, String)> {
    let norm = rc_vfs::normalize_long_path(path);
    let file = File::open(&norm).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_CONTENT_SEARCH_BYTES {
        return None;
    }
    let mut sniff = [0u8; 8192];
    let mut limited = file.take(MAX_CONTENT_SEARCH_BYTES + 1);
    let n = limited.read(&mut sniff).ok()?;
    // Quick binary sniff on the first 8 KiB so binary blobs are skipped cleanly.
    if sniff[..n].contains(&0) {
        return None;
    }
    let mut buf = Vec::with_capacity((meta.len() as usize).min(64 * 1024));
    buf.extend_from_slice(&sniff[..n]);
    limited.read_to_end(&mut buf).ok()?;
    if buf.len() as u64 > MAX_CONTENT_SEARCH_BYTES {
        return None;
    }
    for (idx, raw_line) in buf.split(|&b| b == b'\n').enumerate() {
        if idx & 0xFF == 0 && cancel.load(Ordering::Relaxed) {
            return None;
        }
        let line_bytes = raw_line.strip_suffix(b"\r").unwrap_or(raw_line);
        let text = String::from_utf8_lossy(line_bytes);
        let found = if case_sensitive {
            text.contains(needle)
        } else {
            text.to_lowercase().contains(needle)
        };
        if found {
            return Some((idx + 1, truncate_preview(&text)));
        }
    }
    None
}

/// Convert search hits into entries ready for `VirtualListFs` (Feed to Listbox).
pub fn hits_to_virtual_entries(hits: Vec<SearchHit>) -> Vec<FileEntry> {
    hits.into_iter().map(|h| h.entry).collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QuickJumpScope {
    #[default]
    AllDrives,
    CurrentDir,
    CurrentDrive,
}

impl QuickJumpScope {
    pub fn next(self) -> Self {
        match self {
            Self::AllDrives => Self::CurrentDir,
            Self::CurrentDir => Self::CurrentDrive,
            Self::CurrentDrive => Self::AllDrives,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuickJumpEngine {
    Everything,
    Spotlight,
    Plocate,
    Builtin,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuickJumpHit {
    pub name: String,
    pub path: PathBuf,
    pub parent_display: String,
    pub is_dir: bool,
    pub in_current_tree: bool,
}

fn filename_match_tier(name_lower: &str, needle_lower: &str) -> u8 {
    if needle_lower.is_empty() {
        return 3;
    }
    if name_lower == needle_lower {
        0
    } else if name_lower.starts_with(needle_lower) {
        1
    } else if name_lower.contains(needle_lower) {
        2
    } else {
        3
    }
}

/// Deduplicate Quick-Jump hits by path, pin matches inside `current_dir` tree to the top,
/// and rank by direct child, filename match quality, folders first, path length, and natural pinyin order.
pub fn rank_and_dedup_quick_jump_hits(
    hits: Vec<QuickJumpHit>,
    current_dir: Option<&Path>,
    query: &str,
    max_results: usize,
) -> Vec<QuickJumpHit> {
    let dedup_key = |p: &Path| -> PathBuf {
        #[cfg(windows)]
        {
            PathBuf::from(p.to_string_lossy().replace('/', "\\").to_ascii_lowercase())
        }
        #[cfg(not(windows))]
        {
            p.to_path_buf()
        }
    };
    let dir_key = current_dir.map(dedup_key);
    let mut map: HashMap<PathBuf, QuickJumpHit> = HashMap::with_capacity(hits.len());
    for mut hit in hits {
        let hkey = dedup_key(&hit.path);
        let in_tree = dir_key
            .as_ref()
            .is_some_and(|dir| hkey.starts_with(dir) && hkey != *dir);
        hit.in_current_tree |= in_tree;
        map.entry(hkey)
            .and_modify(|existing| {
                existing.in_current_tree |= hit.in_current_tree;
                existing.is_dir |= hit.is_dir;
            })
            .or_insert(hit);
    }

    let needle = query.trim().to_lowercase();
    let mut out: Vec<QuickJumpHit> = map.into_values().collect();
    out.sort_by(|a, b| {
        let a_direct = current_dir.is_some_and(|d| a.path.parent() == Some(d));
        let b_direct = current_dir.is_some_and(|d| b.path.parent() == Some(d));
        let a_tier = filename_match_tier(&a.name.to_lowercase(), &needle);
        let b_tier = filename_match_tier(&b.name.to_lowercase(), &needle);
        (!a.in_current_tree)
            .cmp(&(!b.in_current_tree))
            .then_with(|| (!a_direct).cmp(&(!b_direct)))
            .then_with(|| a_tier.cmp(&b_tier))
            .then_with(|| (!a.is_dir).cmp(&(!b.is_dir)))
            .then_with(|| a.path.as_os_str().len().cmp(&b.path.as_os_str().len()))
            .then_with(|| natural_pinyin_cmp(&a.name, &b.name))
    });
    out.truncate(max_results);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(query: SearchQuery) -> Vec<SearchHit> {
        let rx = BuiltinSearchEngine::spawn(query, Arc::new(AtomicBool::new(false)));
        let mut hits = Vec::new();
        while let Ok(ev) = rx.recv() {
            match ev {
                SearchEvent::Hit(h) => hits.push(h),
                SearchEvent::Done { .. } => break,
                SearchEvent::Error(e) => panic!("{e}"),
            }
        }
        hits
    }

    #[test]
    fn parallel_search_filename_and_content() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("notes.md"), "hello RustCommander\n").unwrap();
        std::fs::write(dir.path().join("other.txt"), "nothing here\n").unwrap();

        let mut q = SearchQuery::simple(dir.path().to_path_buf(), "*.md");
        q.content_pattern = Some("rustcommander".into());
        let hits = collect(q);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].entry.name, "notes.md");
        assert_eq!(hits[0].matched_line, Some(1));
        assert_eq!(
            hits[0].matched_preview.as_deref(),
            Some("hello RustCommander")
        );
        assert_eq!(hits_to_virtual_entries(hits).len(), 1);
    }

    #[test]
    fn chinese_content_and_subdir_depth() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("子目录");
        std::fs::create_dir_all(&sub).unwrap();
        std::fs::write(
            dir.path().join("报告.txt"),
            "第一行\n包含中文关键字的内容\n",
        )
        .unwrap();
        std::fs::write(sub.join("深层.txt"), "包含中文关键字的内容\n").unwrap();

        let mut q_shallow = SearchQuery::simple(dir.path().to_path_buf(), "");
        q_shallow.content_pattern = Some("中文关键字".into());
        q_shallow.include_subdirs = false;
        let shallow_hits = collect(q_shallow);
        assert_eq!(shallow_hits.len(), 1);
        assert_eq!(shallow_hits[0].entry.name, "报告.txt");
        assert_eq!(shallow_hits[0].matched_line, Some(2));

        let mut q_deep = SearchQuery::simple(dir.path().to_path_buf(), "bg");
        q_deep.content_pattern = Some("中文关键字".into());
        let deep_hits = collect(q_deep);
        assert_eq!(deep_hits.len(), 1);
        assert_eq!(deep_hits[0].entry.name, "报告.txt");
    }

    #[test]
    fn quick_jump_scope_cycles_and_ranks_current_tree_first() {
        assert_eq!(QuickJumpScope::AllDrives.next(), QuickJumpScope::CurrentDir);
        assert_eq!(
            QuickJumpScope::CurrentDir.next(),
            QuickJumpScope::CurrentDrive
        );
        assert_eq!(
            QuickJumpScope::CurrentDrive.next(),
            QuickJumpScope::AllDrives
        );

        let cur = Path::new("/work/proj");
        let hits = vec![
            QuickJumpHit {
                name: "main.rs".into(),
                path: PathBuf::from("/other/main.rs"),
                parent_display: "/other".into(),
                is_dir: false,
                in_current_tree: false,
            },
            QuickJumpHit {
                name: "main.rs".into(),
                path: PathBuf::from("/work/proj/sub/main.rs"),
                parent_display: "/work/proj/sub".into(),
                is_dir: false,
                in_current_tree: false,
            },
            QuickJumpHit {
                name: "main_helper.rs".into(),
                path: PathBuf::from("/work/proj/main_helper.rs"),
                parent_display: "/work/proj".into(),
                is_dir: false,
                in_current_tree: false,
            },
            QuickJumpHit {
                name: "main.rs".into(),
                path: PathBuf::from("/work/proj/sub/main.rs"),
                parent_display: "/work/proj/sub".into(),
                is_dir: false,
                in_current_tree: true,
            },
        ];
        let ranked = rank_and_dedup_quick_jump_hits(hits, Some(cur), "main", 10);
        assert_eq!(ranked.len(), 3);
        assert_eq!(ranked[0].path, PathBuf::from("/work/proj/main_helper.rs"));
        assert!(ranked[0].in_current_tree);
        assert_eq!(ranked[1].path, PathBuf::from("/work/proj/sub/main.rs"));
        assert!(ranked[1].in_current_tree);
        assert_eq!(ranked[2].path, PathBuf::from("/other/main.rs"));
        assert!(!ranked[2].in_current_tree);
    }
}
