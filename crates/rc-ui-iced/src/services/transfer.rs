//! Transfer job executor backed by `rc_core::TransferEngine`.
//! Throttles progress events to <= 10 Hz, cancels promptly if output drops,
//! and always emits a terminal `Finished` event.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use iced::futures::SinkExt;
use iced::{stream, Task};
use rc_core::{
    TransferControl, TransferEngine, TransferEvent, TransferJob, TransferKind, TransferProgress,
    TransferStatus,
};

use crate::message::Message;
use crate::state::event::TransferEventMsg;
use crate::state::BackendEvent;

const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

pub fn run_transfer(
    job_id: u64,
    kind: TransferKind,
    sources: Vec<PathBuf>,
    dst_dir: PathBuf,
    control: TransferControl,
) -> Task<Message> {
    let total_files = sources.len();
    let job = TransferJob {
        id: job_id,
        kind,
        sources,
        destination_dir: dst_dir,
    };

    Task::run(
        stream::channel(32, async move |mut output| {
            let ctrl_cancel = control.clone();
            let rx = TransferEngine::spawn_job(job, control);
            let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
            let mut saw_finished = false;

            while let Ok(ev) = rx.recv_async().await {
                match ev {
                    TransferEvent::Progress(prog) => {
                        let now = Instant::now();
                        let is_final = prog.bytes_total > 0 && prog.bytes_done >= prog.bytes_total;
                        if is_final || now.duration_since(last_emit) >= PROGRESS_INTERVAL {
                            last_emit = now;
                            if output
                                .send(Message::Backend(BackendEvent::Transfer {
                                    job_id,
                                    event: TransferEventMsg::Progress(prog),
                                }))
                                .await
                                .is_err()
                            {
                                ctrl_cancel.cancel();
                                return;
                            }
                        }
                    }
                    TransferEvent::Conflict { info, respond } => {
                        if output
                            .send(Message::Backend(BackendEvent::Transfer {
                                job_id,
                                event: TransferEventMsg::Conflict { info, respond },
                            }))
                            .await
                            .is_err()
                        {
                            ctrl_cancel.cancel();
                            return;
                        }
                    }
                    TransferEvent::Finished(prog) => {
                        saw_finished = true;
                        let _ = output
                            .send(Message::Backend(BackendEvent::Transfer {
                                job_id,
                                event: TransferEventMsg::Finished(prog),
                            }))
                            .await;
                        break;
                    }
                }
            }

            if !saw_finished {
                let _ = output
                    .send(Message::Backend(BackendEvent::Transfer {
                        job_id,
                        event: TransferEventMsg::Finished(TransferProgress {
                            job_id,
                            kind,
                            status: TransferStatus::Failed,
                            current_file: None,
                            bytes_done: 0,
                            bytes_total: 0,
                            files_done: 0,
                            files_total: total_files,
                            bytes_per_sec: 0,
                            error: Some("Transfer worker exited unexpectedly".into()),
                        }),
                    }))
                    .await;
            }
        }),
        |m| m,
    )
}
