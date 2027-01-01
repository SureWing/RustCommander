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
    _everything_instance: Option<String>,
    cancel: Arc<AtomicBool>,
) -> Task<Message> {
    Task::run(
        stream::channel(64, async move |mut output| {
            let _ = output
                .send(Message::Backend(BackendEvent::SearchEngineInfo {
                    generation,
                    engine: QuickJumpEngine::Builtin,
                }))
                .await;

            let rx = BuiltinSearchEngine::spawn(query, cancel);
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
                    break;
                }
            }
            if !saw_done {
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

            let q_lower = q.to_lowercase();
            let mut immediate_hits = Vec::new();
            for p in req.hotlist_paths.iter().chain(req.recent_paths.iter()) {
                let s = p.to_string_lossy().to_lowercase();
                if s.contains(&q_lower) {
                    immediate_hits.push(quick_jump_hit_from_path(
                        p.clone(),
                        p.is_dir(),
                        req.current_dir.as_deref(),
                    ));
                }
            }
            if !immediate_hits.is_empty() {
                let ranked = rank_and_dedup_quick_jump_hits(
                    immediate_hits.clone(),
                    req.current_dir.as_deref(),
                    &q,
                    120,
                );
                let _ = output
                    .send(Message::Backend(BackendEvent::QuickJumpResults {
                        generation,
                        hits: ranked,
                        engine: QuickJumpEngine::Builtin,
                        done: false,
                    }))
                    .await;
            }

            let scope_dir = match req.scope {
                QuickJumpScope::AllDrives => None,
                QuickJumpScope::CurrentDir => req.current_dir.clone(),
                QuickJumpScope::CurrentDrive => req
                    .current_dir
                    .as_ref()
                    .and_then(|d| d.ancestors().last().map(Path::to_path_buf)),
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

                // Fallback: builtin search scoped to current dir / home.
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
