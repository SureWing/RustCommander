//! Asynchronous native OS icon extraction (results cached as `image::Handle` in `App`).

use std::path::PathBuf;

use iced::futures::SinkExt;
use iced::{stream, Task};

use crate::message::Message;
use crate::state::BackendEvent;

pub fn request_icons(items: Vec<(String, PathBuf, bool, String)>) -> Task<Message> {
    if items.is_empty() {
        return Task::none();
    }
    Task::run(
        stream::channel(64, async move |mut output| {
            for (key, path, is_dir, ext) in items {
                let data = tokio::task::spawn_blocking(move || {
                    rc_platform::extract_native_icon(&path, is_dir, &ext)
                })
                .await
                .ok()
                .flatten();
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
        }),
        |m| m,
    )
}
