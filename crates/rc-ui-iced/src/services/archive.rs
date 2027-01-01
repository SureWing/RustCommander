//! Archive compression and extraction workers with <= 10 Hz throttled progress
//! and guaranteed terminal `ArchiveFinished` events.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::SinkExt;
use iced::{stream, Task};
use rc_core::{
    compress_to_zip_with_progress, extract_archive_with_progress, ArchiveError, ArchiveFormat,
};

use crate::message::Message;
use crate::state::BackendEvent;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub fn run_compress_zip(
    generation: u64,
    sources: Vec<PathBuf>,
    output_zip: PathBuf,
    target_dir: PathBuf,
    cancel: Arc<AtomicBool>,
) -> Task<Message> {
    Task::run(
        stream::channel(32, async move |mut output| {
            let (tx, rx) = flume::unbounded();
            let out_zip = output_zip.clone();
            let worker = tokio::task::spawn_blocking(move || {
                let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
                compress_to_zip_with_progress(&sources, &out_zip, &cancel, |prog| {
                    let now = Instant::now();
                    if now.duration_since(last_emit) >= PROGRESS_INTERVAL {
                        last_emit = now;
                        let _ = tx.send(prog);
                    }
                })
            });

            let mut worker = std::pin::pin!(worker);
            loop {
                tokio::select! {
                    biased;
                    msg = rx.recv_async() => {
                        match msg {
                            Ok(progress) => {
                                let _ = output
                                    .send(Message::Backend(BackendEvent::ArchiveProgress {
                                        generation,
                                        progress,
                                    }))
                                    .await;
                            }
                            Err(_) => break,
                        }
                    }
                    res = &mut worker => {
                        let fin = finish_compress(generation, target_dir, res);
                        let _ = output.send(Message::Backend(fin)).await;
                        return;
                    }
                }
            }

            let res = worker.await;
            let fin = finish_compress(generation, target_dir, res);
            let _ = output.send(Message::Backend(fin)).await;
        }),
        |m| m,
    )
}

fn finish_compress(
    generation: u64,
    target_dir: PathBuf,
    res: Result<Result<PathBuf, ArchiveError>, tokio::task::JoinError>,
) -> BackendEvent {
    match res {
        Ok(Ok(path)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir,
            message: format!(
                "Created {}",
                path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
            ),
            output_path: Some(path),
            is_error: false,
            cancelled: false,
        },
        Ok(Err(ArchiveError::Cancelled)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir,
            output_path: None,
            message: "Archive cancelled".into(),
            is_error: false,
            cancelled: true,
        },
        Ok(Err(e)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir,
            output_path: None,
            message: e.to_string(),
            is_error: true,
            cancelled: false,
        },
        Err(e) => BackendEvent::ArchiveFinished {
            generation,
            target_dir,
            output_path: None,
            message: e.to_string(),
            is_error: true,
            cancelled: false,
        },
    }
}

pub fn run_extract_archive(
    generation: u64,
    archive_path: PathBuf,
    dest_dir: PathBuf,
    _format: ArchiveFormat,
    cancel: Arc<AtomicBool>,
) -> Task<Message> {
    Task::run(
        stream::channel(32, async move |mut output| {
            let (tx, rx) = flume::unbounded();
            let dst = dest_dir.clone();
            let worker = tokio::task::spawn_blocking(move || {
                let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
                extract_archive_with_progress(&archive_path, &dst, &cancel, |prog| {
                    let now = Instant::now();
                    if now.duration_since(last_emit) >= PROGRESS_INTERVAL {
                        last_emit = now;
                        let _ = tx.send(prog);
                    }
                })
            });

            let mut worker = std::pin::pin!(worker);
            loop {
                tokio::select! {
                    biased;
                    msg = rx.recv_async() => {
                        match msg {
                            Ok(progress) => {
                                let _ = output
                                    .send(Message::Backend(BackendEvent::ArchiveProgress {
                                        generation,
                                        progress,
                                    }))
                                    .await;
                            }
                            Err(_) => break,
                        }
                    }
                    res = &mut worker => {
                        let fin = finish_extract(generation, dest_dir, res);
                        let _ = output.send(Message::Backend(fin)).await;
                        return;
                    }
                }
            }

            let res = worker.await;
            let fin = finish_extract(generation, dest_dir, res);
            let _ = output.send(Message::Backend(fin)).await;
        }),
        |m| m,
    )
}

fn finish_extract(
    generation: u64,
    target_dir: PathBuf,
    res: Result<Result<PathBuf, ArchiveError>, tokio::task::JoinError>,
) -> BackendEvent {
    let parent = target_dir
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| target_dir.clone());
    match res {
        Ok(Ok(out)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: parent,
            message: format!("Extracted to {}", out.display()),
            output_path: Some(out),
            is_error: false,
            cancelled: false,
        },
        Ok(Err(ArchiveError::Cancelled)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: parent,
            output_path: None,
            message: "Extraction cancelled".into(),
            is_error: false,
            cancelled: true,
        },
        Ok(Err(e)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: parent,
            output_path: None,
            message: e.to_string(),
            is_error: true,
            cancelled: false,
        },
        Err(e) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: parent,
            output_path: None,
            message: e.to_string(),
            is_error: true,
            cancelled: false,
        },
    }
}
