use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use flume::{Receiver, Sender};
use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

#[derive(Debug, Clone)]
pub enum WatchEvent {
    Changed(PathBuf),
}

/// Debounced directory watcher built on `notify` (150ms per-path coalescing).
pub struct DirectoryWatcher {
    watcher: RecommendedWatcher,
    watched: Vec<PathBuf>,
}

impl DirectoryWatcher {
    pub fn new(debounce: Duration) -> notify::Result<(Self, Receiver<WatchEvent>)> {
        let (tx, rx): (Sender<WatchEvent>, Receiver<WatchEvent>) = flume::unbounded();
        let last_emit: Arc<Mutex<HashMap<PathBuf, Instant>>> = Arc::new(Mutex::new(HashMap::new()));

        let watcher = notify::recommended_watcher(move |res: notify::Result<Event>| {
            let Ok(event) = res else {
                return;
            };
            let now = Instant::now();
            let Ok(mut map) = last_emit.lock() else {
                return;
            };
            for path in event.paths {
                let dir = path
                    .parent()
                    .map(PathBuf::from)
                    .unwrap_or_else(|| path.clone());
                let should_send = map
                    .get(&dir)
                    .is_none_or(|prev| now.duration_since(*prev) >= debounce);
                if should_send {
                    map.insert(dir.clone(), now);
                    let _ = tx.send(WatchEvent::Changed(dir));
                }
            }
        })?;

        Ok((
            Self {
                watcher,
                watched: Vec::new(),
            },
            rx,
        ))
    }

    pub fn set_watched_dirs(&mut self, dirs: Vec<PathBuf>) {
        for old in self.watched.drain(..) {
            let _ = self.watcher.unwatch(&old);
        }
        for dir in dirs {
            if self
                .watcher
                .watch(&dir, RecursiveMode::NonRecursive)
                .is_ok()
            {
                self.watched.push(dir);
            }
        }
    }
}
