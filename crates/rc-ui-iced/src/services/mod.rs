//! Effect executors: the only place (besides `platform.rs`) that performs I/O.
//! Each effect becomes an iced `Task` whose output is fed back as `Message::Backend`.

mod fs;

use iced::Task;

use crate::message::Message;
use crate::state::{BackendEvent, Effect};

pub fn run(effect: Effect) -> Task<Message> {
    match effect {
        Effect::LoadDir {
            pane,
            generation,
            path,
            include_hidden,
        } => {
            let req_path = path.clone();
            Task::perform(fs::load_dir(path, include_hidden), move |result| {
                Message::Backend(BackendEvent::DirLoaded {
                    pane,
                    generation,
                    path: req_path.clone(),
                    result,
                })
            })
        }
        Effect::OpenWithSystem(path) => Task::perform(fs::open_with_system(path), |res| {
            Message::Backend(BackendEvent::OpenFinished(res))
        }),
        Effect::Ui(_) => {
            debug_assert!(false, "UI effects are handled in app.rs");
            Task::none()
        }
    }
}
