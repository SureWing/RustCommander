use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flume::{Receiver, Sender};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Debug, Clone)]
pub enum WatchEvent {
    Changed(PathBuf),
}

fn canonical_watch_key(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(rc_vfs::normalize_long_path(path))
        .unwrap_or_else(|_| path.to_path_buf());
    #[cfg(windows)]
    {
        let stripped = rc_vfs::strip_extended_path_prefix(&resolved.to_string_lossy());
        PathBuf::from(stripped.replace('/', "\\").to_lowercase())
    }
    #[cfg(not(windows))]
    {
        resolved
    }
}

type WatchedMap = Arc<Mutex<Arc<HashMap<PathBuf, PathBuf>>>>;
type PendingMap = Arc<Mutex<HashMap<PathBuf, (Instant, Instant)>>>;

/// Trailing-edge debounced directory watcher built on `notify`.
/// Coalesces bursts of filesystem events within `debounce` while enforcing a max latency
/// cap so continuously written directories still refresh the UI promptly.
pub struct DirectoryWatcher {
    watcher: RecommendedWatcher,
    watched: Vec<PathBuf>,
    /// Snapshot of `canonical_watch_key(dir) -> original_watched_dir`, swapped atomically in `set_watched_dirs`.
    watched_map: WatchedMap,
    stop: Arc<AtomicBool>,
}

const MAX_PENDING_DIRS: usize = 256;
const MAX_DEBOUNCE_LATENCY: Duration = Duration::from_millis(900);

impl DirectoryWatcher {
    pub fn new(debounce: Duration) -> notify::Result<(Self, Receiver<WatchEvent>)> {
        let (tx, rx): (Sender<WatchEvent>, Receiver<WatchEvent>) = flume::unbounded();
        // Map watched dir -> (first_seen, last_seen).
        let pending: PendingMap = Arc::new(Mutex::new(HashMap::new()));
        let watched_map: WatchedMap = Arc::new(Mutex::new(Arc::new(HashMap::new())));
        let stop = Arc::new(AtomicBool::new(false));

        let pending_cb = pending.clone();
        let watched_cb = watched_map.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            let now = Instant::now();
            // O(1) Arc pointer clone instead of cloning the whole HashMap/HashSet per event.
            let watched_snapshot = watched_cb.lock().ok().map(|g| Arc::clone(&g));
            let Ok(mut map) = pending_cb.lock() else {
                return;
            };
            for path in event.paths {
                let p_key = canonical_watch_key(&path);
                let dir = if let Some(orig) = watched_snapshot.as_ref().and_then(|s| s.get(&p_key))
                {
                    orig.clone()
                } else if let Some(parent) = path.parent() {
                    let parent_key = canonical_watch_key(parent);
                    watched_snapshot
                        .as_ref()
                        .and_then(|s| s.get(&parent_key).cloned())
                        .unwrap_or_else(|| parent.to_path_buf())
                } else {
                    path
                };
                map.entry(dir)
                    .and_modify(|(_, last)| *last = now)
                    .or_insert((now, now));
            }
            // Hard-bound memory under event bursts by evicting the most recently added/updated
            // entry so directories closest to flushing still fire promptly.
            while map.len() > MAX_PENDING_DIRS {
                if let Some(newest_key) = map
                    .iter()
                    .max_by_key(|(_, (_, last))| *last)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&newest_key);
                } else {
                    break;
                }
            }
        })?;

        let stop_bg = stop.clone();
        let tx_bg = tx;
        let max_wait = MAX_DEBOUNCE_LATENCY.max(debounce);
        let poll_interval =
            (debounce / 3).clamp(Duration::from_millis(20), Duration::from_millis(60));
        if let Err(e) = std::thread::Builder::new()
            .name("rc-dir-watcher-debounce".to_string())
            .spawn(move || {
                while !stop_bg.load(Ordering::Relaxed) {
                    std::thread::sleep(poll_interval);
                    let now = Instant::now();
                    let ready: Vec<PathBuf> = {
                        let Ok(mut map) = pending.lock() else {
                            continue;
                        };
                        let mut out = Vec::new();
                        map.retain(|dir, (first_seen, last_seen)| {
                            if now.duration_since(*last_seen) >= debounce
                                || now.duration_since(*first_seen) >= max_wait
                            {
                                out.push(dir.clone());
                                false
                            } else {
                                true
                            }
                        });
                        out
                    };
                    for dir in ready {
                        if tx_bg.send(WatchEvent::Changed(dir)).is_err() {
                            return;
                        }
                    }
                }
            })
        {
            tracing::warn!(error = %e, "failed to spawn directory watcher debounce thread");
        }

        Ok((
            Self {
                watcher,
                watched: Vec::new(),
                watched_map,
                stop,
            },
            rx,
        ))
    }

    pub fn set_watched_dirs(&mut self, dirs: Vec<PathBuf>) {
        let next_set: HashSet<PathBuf> = dirs.into_iter().collect();
        let cur_set: HashSet<PathBuf> = self.watched.iter().cloned().collect();

        for old in cur_set.difference(&next_set) {
            let _ = self.watcher.unwatch(old);
        }
        self.watched.retain(|d| next_set.contains(d));

        for dir in next_set.difference(&cur_set) {
            if self.watcher.watch(dir, RecursiveMode::NonRecursive).is_ok() {
                self.watched.push(dir.clone());
            }
        }
        let next_map: HashMap<PathBuf, PathBuf> = self
            .watched
            .iter()
            .map(|d| (canonical_watch_key(d), d.clone()))
            .collect();
        if let Ok(mut ws) = self.watched_map.lock() {
            *ws = Arc::new(next_map);
        }
    }
}

impl Drop for DirectoryWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
