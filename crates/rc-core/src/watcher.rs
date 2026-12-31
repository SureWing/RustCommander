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
/// Coalesces bursts of filesystem events within `debounce` so the final write always refreshes the UI.
pub struct DirectoryWatcher {
    watcher: RecommendedWatcher,
    watched: Vec<PathBuf>,
    stop: Arc<AtomicBool>,
}

impl DirectoryWatcher {
    pub fn new(debounce: Duration) -> notify::Result<(Self, Receiver<WatchEvent>)> {
        let (tx, rx): (Sender<WatchEvent>, Receiver<WatchEvent>) = flume::unbounded();
        let pending: Arc<Mutex<HashMap<PathBuf, Instant>>> = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(AtomicBool::new(false));

        let pending_cb = pending.clone();
        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            let now = Instant::now();
            let Ok(mut map) = pending_cb.lock() else {
                return;
            };
            for path in event.paths {
                let dir = path
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| path.clone());
                map.insert(dir, now);
            }
            // Bound memory if an external process touches many unrelated paths.
            if map.len() > 256 {
                let cutoff = now.checked_sub(Duration::from_secs(10)).unwrap_or(now);
                map.retain(|_, ts| *ts >= cutoff);
            }
        })?;

        let stop_bg = stop.clone();
        let tx_bg = tx;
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
                        map.retain(|dir, last_seen| {
                            if now.duration_since(*last_seen) >= debounce {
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
    }
}

impl Drop for DirectoryWatcher {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}
