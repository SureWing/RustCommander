//! Search & QuickJump async workers backed by `rc_core::BuiltinSearchEngine` and
//! `rc_platform::search_index` (Everything / Spotlight / plocate).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use iced::futures::SinkExt;
use iced::{stream, Task};
use rc_core::{
    rank_and_dedup_quick_jump_hits, BuiltinSearchEngine, QuickJumpEngine, QuickJumpHit,
    QuickJumpScope, SearchEvent, SearchQuery,
};
use rc_platform::IndexBackend;

use crate::message::Message;
use crate::state::BackendEvent;

fn index_backend_to_engine(backend: IndexBackend) -> QuickJumpEngine {
    match backend {
        IndexBackend::Everything => QuickJumpEngine::Everything,
        IndexBackend::Spotlight => QuickJumpEngine::Spotlight,
        IndexBackend::Plocate => QuickJumpEngine::Plocate,
    }
}

fn quick_jump_hit_from_path(
    path: PathBuf,
    is_dir: bool,
    current_dir: Option<&Path>,
) -> QuickJumpHit {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| path.to_string_lossy().into_owned());
    let parent_display = path
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_default();
    let in_current_tree = current_dir.is_some_and(|dir| path.starts_with(dir) && path != dir);
    QuickJumpHit {
        name,
        path,
        parent_display,
        is_dir,
        in_current_tree,
    }
}

pub fn run_search(
    generation: u64,
    query: SearchQuery,
    everything_instance: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Task<Message> {
    Task::run(
        stream::channel(64, async move |mut output| {
            // Try fast index search for filename-only queries when available.
            if query.content_pattern.is_none() && query.include_subdirs {
                let q_str = query.name_pattern.trim().to_string();
                if !q_str.is_empty() {
                    let root_bg = query.root.clone();
                    let ev_bg = everything_instance.clone();
                    let cancel_bg = Arc::clone(&cancel);
                    let cs = query.case_sensitive;
                    let rx_flag = query.use_regex;
                    let max_r = query.max_results;
                    let indexed = tokio::task::spawn_blocking(move || {
                        rc_platform::search_index(
                            &q_str,
                            Some(&root_bg),
                            cs,
                            rx_flag,
                            max_r,
                            ev_bg.as_deref(),
                            &cancel_bg,
                        )
                    })
                    .await
                    .ok()
                    .flatten();

                    if cancel.load(Ordering::Relaxed) {
                        return;
                    }
                    if let Some((backend, hits)) = indexed {
                        let _ = output
                            .send(Message::Backend(BackendEvent::SearchEngineInfo {
                                generation,
                                engine: index_backend_to_engine(backend),
                            }))
                            .await;
                        let matched = hits.len();
                        for h in hits {
                            if cancel.load(Ordering::Relaxed) {
                                return;
                            }
                            let name = h
                                .path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            let (stem, extension) = rc_vfs::split_name_ext(&name, h.is_dir);
                            let entry = rc_vfs::FileEntry {
                                name,
                                stem,
                                extension,
                                path: h.path,
                                kind: if h.is_dir {
                                    rc_vfs::EntryKind::Dir
                                } else {
                                    rc_vfs::EntryKind::File
                                },
                                size: 0,
                                modified: None,
                                created: None,
                                accessed: None,
                                unix_mode: None,
                                flags: rc_vfs::FileFlags::empty(),
                            };
                            if output
                                .send(Message::Backend(BackendEvent::Search {
                                    generation,
                                    event: SearchEvent::Hit(rc_core::SearchHit {
                                        entry,
                                        matched_line: None,
                                        matched_preview: None,
                                    }),
                                }))
                                .await
                                .is_err()
                            {
                                cancel.store(true, Ordering::SeqCst);
                                return;
                            }
                        }
                        let _ = output
                            .send(Message::Backend(BackendEvent::Search {
                                generation,
                                event: SearchEvent::Done {
                                    scanned: matched,
                                    matched,
                                },
                            }))
                            .await;
                        return;
                    }
                }
            }

            if output
                .send(Message::Backend(BackendEvent::SearchEngineInfo {
                    generation,
                    engine: QuickJumpEngine::Builtin,
                }))
                .await
                .is_err()
            {
                cancel.store(true, Ordering::SeqCst);
                return;
            }

            let cancel_w = Arc::clone(&cancel);
            let rx = BuiltinSearchEngine::spawn(query, cancel_w);
            let mut saw_done = false;
            while let Ok(event) = rx.recv_async().await {
                if matches!(event, SearchEvent::Done { .. } | SearchEvent::Error(_)) {
                    saw_done = true;
                }
                if output
                    .send(Message::Backend(BackendEvent::Search { generation, event }))
                    .await
                    .is_err()
                {
                    cancel.store(true, Ordering::SeqCst);
                    return;
                }
            }
            if !saw_done && !cancel.load(Ordering::Relaxed) {
                let _ = output
                    .send(Message::Backend(BackendEvent::Search {
                        generation,
                        event: SearchEvent::Done {
                            scanned: 0,
                            matched: 0,
                        },
                    }))
                    .await;
            }
        }),
        |m| m,
    )
}

pub struct QuickJumpRequest {
    pub generation: u64,
    pub query: String,
    pub scope: QuickJumpScope,
    pub current_dir: Option<PathBuf>,
    pub everything_instance: Option<String>,
    pub hotlist_paths: Vec<PathBuf>,
    pub recent_paths: Vec<PathBuf>,
}

pub fn run_quick_jump(req: QuickJumpRequest, cancel: Arc<AtomicBool>) -> Task<Message> {
    Task::run(
        stream::channel(16, async move |mut output| {
            let generation = req.generation;
            let q = req.query.trim().to_string();
            if q.is_empty() {
                let _ = output
                    .send(Message::Backend(BackendEvent::QuickJumpResults {
                        generation,
                        hits: Vec::new(),
                        engine: QuickJumpEngine::Builtin,
                        done: true,
                    }))
                    .await;
                return;
            }

            // Move hotlist/recent `is_dir()` stats off the async executor thread.
            let q_lower = q.to_lowercase();
            let hot_recent: Vec<PathBuf> = req
                .hotlist_paths
                .into_iter()
                .chain(req.recent_paths)
                .filter(|p| p.to_string_lossy().to_lowercase().contains(&q_lower))
                .collect();
            let cur_for_imm = req.current_dir.clone();
            let cancel_imm = Arc::clone(&cancel);
            let immediate_hits = tokio::task::spawn_blocking(move || {
                let mut out = Vec::new();
                for p in hot_recent {
                    if cancel_imm.load(Ordering::Relaxed) {
                        break;
                    }
                    let is_dir = p.is_dir();
                    out.push(quick_jump_hit_from_path(p, is_dir, cur_for_imm.as_deref()));
                }
                out
            })
            .await
            .unwrap_or_default();

            if cancel.load(Ordering::Relaxed) {
                return;
            }
            if !immediate_hits.is_empty() {
                let ranked = rank_and_dedup_quick_jump_hits(
                    immediate_hits.clone(),
                    req.current_dir.as_deref(),
                    &q,
                    120,
                );
                if output
                    .send(Message::Backend(BackendEvent::QuickJumpResults {
                        generation,
                        hits: ranked,
                        engine: QuickJumpEngine::Builtin,
                        done: false,
                    }))
                    .await
                    .is_err()
                {
                    cancel.store(true, Ordering::SeqCst);
                    return;
                }
            }

            let scope_dir = match req.scope {
                QuickJumpScope::AllDrives => None,
                QuickJumpScope::CurrentDir => req.current_dir.clone().filter(|d| d.is_absolute()),
                QuickJumpScope::CurrentDrive => req
                    .current_dir
                    .as_ref()
                    .filter(|d| d.is_absolute())
                    .and_then(|d| d.ancestors().last().map(Path::to_path_buf))
                    // On POSIX, `/` as scope_dir defeats index-wide filtering.
                    .filter(|root| cfg!(windows) || root != Path::new("/")),
            };

            let q_bg = q.clone();
            let scope_bg = scope_dir.clone();
            let cur_bg = req.current_dir.clone();
            let ev_bg = req.everything_instance.clone();
            let cancel_bg = Arc::clone(&cancel);

            let (engine, mut hits) = tokio::task::spawn_blocking(move || {
                if let Some((backend, idx_hits)) = rc_platform::search_index(
                    &q_bg,
                    scope_bg.as_deref(),
                    false,
                    false,
                    120,
                    ev_bg.as_deref(),
                    &cancel_bg,
                ) {
                    let mapped: Vec<QuickJumpHit> = idx_hits
                        .into_iter()
                        .map(|h| quick_jump_hit_from_path(h.path, h.is_dir, cur_bg.as_deref()))
                        .collect();
                    return (index_backend_to_engine(backend), mapped);
                }

                if cancel_bg.load(Ordering::Relaxed) {
                    return (QuickJumpEngine::Builtin, Vec::new());
                }
                let root = scope_bg
                    .or_else(|| cur_bg.clone())
                    .unwrap_or_else(crate::state::default_start_dir);
                let mut query = SearchQuery::simple(root, format!("*{q_bg}*"));
                query.max_results = 100;
                let rx = BuiltinSearchEngine::spawn(query, cancel_bg);
                let mut out = Vec::new();
                while let Ok(ev) = rx.recv() {
                    match ev {
                        SearchEvent::Hit(h) => {
                            let is_dir = h.entry.is_dir();
                            out.push(quick_jump_hit_from_path(
                                h.entry.path,
                                is_dir,
                                cur_bg.as_deref(),
                            ));
                        }
                        SearchEvent::Done { .. } | SearchEvent::Error(_) => break,
                    }
                }
                (QuickJumpEngine::Builtin, out)
            })
            .await
            .unwrap_or((QuickJumpEngine::Builtin, Vec::new()));

            if cancel.load(Ordering::Relaxed) {
                return;
            }
            hits.extend(immediate_hits);
            let ranked = rank_and_dedup_quick_jump_hits(hits, req.current_dir.as_deref(), &q, 120);
            let _ = output
                .send(Message::Backend(BackendEvent::QuickJumpResults {
                    generation,
                    hits: ranked,
                    engine,
                    done: true,
                }))
                .await;
        }),
        |m| m,
    )
}
