use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use flume::Receiver;
use ignore::WalkBuilder;
use rc_vfs::{FileEntry, LocalFs};
use regex::Regex;

use crate::sort_filter::QuickFilter;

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
    let mut rx = String::with_capacity(pattern.len() + 8);
    if !case_sensitive {
        rx.push_str("(?i)");
    }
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
                        match find_content_line(path, needle, case_sensitive) {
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

            let _ = tx.send(SearchEvent::Done {
                scanned: scanned.load(Ordering::Relaxed),
                matched: matched.load(Ordering::Relaxed).min(max_results),
            });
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
) -> Option<(usize, String)> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > MAX_CONTENT_SEARCH_BYTES {
        return None;
    }
    let file = File::open(path).ok()?;
    let reader = BufReader::new(file);
    for (idx, line) in reader.lines().enumerate() {
        let Ok(text) = line else {
            return None; // Skip binary / non-UTF-8 files cleanly.
        };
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
}
