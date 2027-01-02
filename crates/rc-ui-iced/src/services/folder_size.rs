//! Cancellable folder size workers with <= 10 Hz progress reporting.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::SinkExt;
use iced::{stream, Task};
use rc_core::{calculate_items_size_with_progress, folder_size_cancellable_sync};

use crate::message::Message;
use crate::state::BackendEvent;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub fn run_folder_size(
    generation: u64,
    targets: Vec<PathBuf>,
    cancel: Arc<AtomicBool>,
) -> Task<Message> {
    Task::run(
        stream::channel(32, async move |mut output| {
            let (tx, rx) = flume::unbounded();
            let cancel_w = Arc::clone(&cancel);
            let worker = tokio::spawn(async move {
                let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
                calculate_items_size_with_progress(targets, cancel_w, move |stats| {
                    let now = Instant::now();
                    if now.duration_since(last_emit) >= PROGRESS_INTERVAL {
                        last_emit = now;
                        let _ = tx.send(stats);
                    }
                })
                .await
            });

            let mut worker = std::pin::pin!(worker);
            loop {
                tokio::select! {
                    biased;
                    msg = rx.recv_async() => {
                        match msg {
                            Ok(stats) => {
                                if output
                                    .send(Message::Backend(BackendEvent::FolderSizeProgress {
                                        generation,
                                        stats,
                                        done: false,
                                        cancelled: false,
                                    }))
                                    .await
                                    .is_err()
                                {
                                    cancel.store(true, Ordering::SeqCst);
                                    return;
                                }
                            }
                            Err(_) => break,
                        }
                    }
                    res = &mut worker => {
                        let (stats, done, cancelled) = match res {
                            Ok((stats, cancelled)) => (stats, !cancelled, cancelled),
                            Err(_) => (Default::default(), false, true),
                        };
                        let _ = output
                            .send(Message::Backend(BackendEvent::FolderSizeProgress {
                                generation,
                                stats,
                                done,
                                cancelled,
                            }))
                            .await;
                        return;
                    }
                }
            }
            let (stats, done, cancelled) = match worker.await {
                Ok((stats, cancelled)) => (stats, !cancelled, cancelled),
                Err(_) => (Default::default(), false, true),
            };
            let _ = output
                .send(Message::Backend(BackendEvent::FolderSizeProgress {
                    generation,
                    stats,
                    done,
                    cancelled,
                }))
                .await;
        }),
        |m| m,
    )
}

pub fn run_props_measure(generation: u64, path: PathBuf, cancel: Arc<AtomicBool>) -> Task<Message> {
    Task::perform(
        async move {
            let p = path.clone();
            let size =
                tokio::task::spawn_blocking(move || folder_size_cancellable_sync(&p, &cancel))
                    .await
                    .ok()
                    .flatten();
            (path, size)
        },
        move |(path, size)| {
            Message::Backend(BackendEvent::PropsFolderSizeReady {
                generation,
                path,
                size,
            })
        },
    )
}
