use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flume::{Receiver, Sender};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Debug, Clone)]
pub enum WatchEvent {
    Changed(PathBuf),
}

/// Trailing-edge debounced directory watcher built on `notify`.
/// Coalesces bursts of filesystem events within `debounce` while enforcing a max latency
/// cap so continuously written directories still refresh the UI promptly.
pub struct DirectoryWatcher {
    watcher: RecommendedWatcher,
    watched: Vec<PathBuf>,
    watched_set: Arc<Mutex<HashSet<PathBuf>>>,
    stop: Arc<AtomicBool>,
}

const MAX_PENDING_DIRS: usize = 256;
const MAX_DEBOUNCE_LATENCY: Duration = Duration::from_millis(900);

impl DirectoryWatcher {
    pub fn new(debounce: Duration) -> notify::Result<(Self, Receiver<WatchEvent>)> {
        let (tx, rx): (Sender<WatchEvent>, Receiver<WatchEvent>) = flume::unbounded();
        // Map watched dir -> (first_seen, last_seen).
        let pending: Arc<Mutex<HashMap<PathBuf, (Instant, Instant)>>> =
            Arc::new(Mutex::new(HashMap::new()));
        let watched_set: Arc<Mutex<HashSet<PathBuf>>> = Arc::new(Mutex::new(HashSet::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let pending_cb = pending.clone();
        let watched_cb = watched_set.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            let now = Instant::now();
            let watched_snapshot = watched_cb.lock().ok().map(|s| s.clone());
            let Ok(mut map) = pending_cb.lock() else {
                return;
            };
            for path in event.paths {
                let dir = if watched_snapshot.as_ref().is_some_and(|s| s.contains(&path)) {
                    path
                } else {
                    path.parent()
                        .map(PathBuf::from)
                        .unwrap_or_else(|| path.clone())
                };
                map.entry(dir)
                    .and_modify(|(_, last)| *last = now)
                    .or_insert((now, now));
            }
            // Hard-bound memory under event bursts by evicting oldest entries.
            while map.len() > MAX_PENDING_DIRS {
                if let Some(oldest_key) = map
                    .iter()
                    .min_by_key(|(_, (_, last))| *last)
                    .map(|(k, _)| k.clone())
                {
                    map.remove(&oldest_key);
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
        std::thread::Builder::new()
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
            .ok();

        Ok((
            Self {
                watcher,
                watched: Vec::new(),
                watched_set,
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
        if let Ok(mut ws) = self.watched_set.lock() {
            *ws = self.watched.iter().cloned().collect();
        }
    }
}

impl Drop for DirectoryWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
