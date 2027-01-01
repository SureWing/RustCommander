//! Asynchronous native OS icon extraction with deduplication and bounded concurrency.
//! Results are cached as `image::Handle` in `App`.

use std::collections::HashSet;
use std::path::PathBuf;

use iced::futures::stream::{self as fstream, StreamExt};
use iced::futures::SinkExt;
use iced::{stream, Task};

use crate::message::Message;
use crate::state::BackendEvent;

const ICON_CONCURRENCY: usize = 4;

pub fn request_icons(items: Vec<(String, PathBuf, bool, String)>) -> Task<Message> {
    if items.is_empty() {
        return Task::none();
    }
    let mut seen = HashSet::new();
    let deduped: Vec<_> = items
        .into_iter()
        .filter(|(k, _, _, _)| seen.insert(k.clone()))
        .collect();
    if deduped.is_empty() {
        return Task::none();
    }
    Task::run(
        stream::channel(64, async move |mut output| {
            let mut work = fstream::iter(deduped)
                .map(|(key, path, is_dir, ext)| async move {
                    let res = tokio::task::spawn_blocking(move || {
                        rc_platform::extract_native_icon(&path, is_dir, &ext)
                    })
                    .await;
                    (key, res)
                })
                .buffer_unordered(ICON_CONCURRENCY);

            while let Some((key, res)) = work.next().await {
                match res {
                    Ok(data) => {
                        if output
                            .send(Message::Backend(BackendEvent::NativeIconReady {
                                key,
                                data,
                            }))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(join_err) => {
                        tracing::warn!(key = %key, error = %join_err, "native icon worker panicked");
                        // Do not cache `None` on worker panic; clear in-flight status only.
                        if output
                            .send(Message::Backend(BackendEvent::NativeIconFailed { key }))
                            .await
                            .is_err()
                        {
                            break;
                        }
                    }
                }
            }
        }),
        |m| m,
    )
}
