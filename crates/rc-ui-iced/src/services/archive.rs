//! Archive compression and extraction workers with <= 10 Hz throttled progress
//! (bypassing throttle for final 100% progress) and guaranteed terminal events.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use iced::futures::SinkExt;
use iced::{stream, Task};
use rc_core::{
    archive_stem, compress_to_zip_with_progress, default_zip_output_path,
    extract_archive_with_progress, generate_copy_name, ArchiveError, ArchiveFormat,
    ArchiveProgress, Locale,
};

use crate::message::Message;
use crate::state::BackendEvent;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

fn should_emit_progress(prog: &ArchiveProgress, last_emit: Instant) -> bool {
    let is_final = (prog.bytes_total > 0 && prog.bytes_done >= prog.bytes_total)
        || (prog.files_total > 0 && prog.files_done >= prog.files_total);
    is_final || last_emit.elapsed() >= PROGRESS_INTERVAL
}

pub fn run_compress_zip(
    generation: u64,
    sources: Vec<PathBuf>,
    target_dir: PathBuf,
    cancel: Arc<AtomicBool>,
) -> Task<Message> {
    Task::run(
        stream::channel(32, async move |mut output| {
            let (tx, rx) = flume::unbounded();
            let cancel_w = Arc::clone(&cancel);
            let t_dir = target_dir.clone();
            let worker = tokio::task::spawn_blocking(move || {
                // Compute collision-free output path off the UI thread.
                let out_zip = default_zip_output_path(&sources, &t_dir);
                let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
                compress_to_zip_with_progress(&sources, &out_zip, &cancel_w, |prog| {
                    if should_emit_progress(&prog, last_emit) {
                        last_emit = Instant::now();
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
                                if output
                                    .send(Message::Backend(BackendEvent::ArchiveProgress {
                                        generation,
                                        progress,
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
    refresh_dir: PathBuf,
    into_subfolder: bool,
    locale: Locale,
    _format: ArchiveFormat,
    cancel: Arc<AtomicBool>,
) -> Task<Message> {
    Task::run(
        stream::channel(32, async move |mut output| {
            let (tx, rx) = flume::unbounded();
            let cancel_w = Arc::clone(&cancel);
            let parent_dir = refresh_dir.clone();
            let worker = tokio::task::spawn_blocking(move || {
                // Compute collision-free subfolder path off the UI thread when `into_subfolder`.
                let (dest_dir, created_subfolder) = if into_subfolder {
                    let stem = archive_stem(&archive_path);
                    let mut candidate = parent_dir.join(&stem);
                    if std::fs::symlink_metadata(rc_vfs::normalize_long_path(&candidate)).is_ok() {
                        let unique = generate_copy_name(&parent_dir, &stem, true, locale);
                        candidate = parent_dir.join(unique);
                    }
                    (candidate, true)
                } else {
                    (parent_dir.clone(), false)
                };
                let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
                let res =
                    extract_archive_with_progress(&archive_path, &dest_dir, &cancel_w, |prog| {
                        if should_emit_progress(&prog, last_emit) {
                            last_emit = Instant::now();
                            let _ = tx.send(prog);
                        }
                    });
                // If cancelled before finishing a newly created subfolder, remove it if empty.
                if created_subfolder && matches!(res, Err(ArchiveError::Cancelled)) {
                    let _ = std::fs::remove_dir(rc_vfs::normalize_long_path(&dest_dir));
                }
                res
            });

            let mut worker = std::pin::pin!(worker);
            loop {
                tokio::select! {
                    biased;
                    msg = rx.recv_async() => {
                        match msg {
                            Ok(progress) => {
                                if output
                                    .send(Message::Backend(BackendEvent::ArchiveProgress {
                                        generation,
                                        progress,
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
                        let fin = finish_extract(generation, refresh_dir, into_subfolder, res);
                        let _ = output.send(Message::Backend(fin)).await;
                        return;
                    }
                }
            }

            let res = worker.await;
            let fin = finish_extract(generation, refresh_dir, into_subfolder, res);
            let _ = output.send(Message::Backend(fin)).await;
        }),
        |m| m,
    )
}

fn finish_extract(
    generation: u64,
    refresh_dir: PathBuf,
    into_subfolder: bool,
    res: Result<Result<PathBuf, ArchiveError>, tokio::task::JoinError>,
) -> BackendEvent {
    match res {
        Ok(Ok(out)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: refresh_dir,
            message: format!("Extracted to {}", out.display()),
            output_path: into_subfolder.then_some(out),
            is_error: false,
            cancelled: false,
        },
        Ok(Err(ArchiveError::Cancelled)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: refresh_dir,
            output_path: None,
            message: "Extraction cancelled".into(),
            is_error: false,
            cancelled: true,
        },
        Ok(Err(e)) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: refresh_dir,
            output_path: None,
            message: e.to_string(),
            is_error: true,
            cancelled: false,
        },
        Err(e) => BackendEvent::ArchiveFinished {
            generation,
            target_dir: refresh_dir,
            output_path: None,
            message: e.to_string(),
            is_error: true,
            cancelled: false,
        },
    }
}
