//! Bridge to native OS facilities that need the window handle.

use std::path::PathBuf;

use iced::{window, Task};

use crate::message::Message;
use crate::state::{BackendEvent, UiAction};

/// Resolve the main window's native handle as an integer (Win32 `HWND`, macOS `NSView*`,
/// X11 window id). Returns `None` on Wayland / unsupported handle types.
pub fn native_window_handle() -> Task<Option<isize>> {
    window::oldest().then(|id| match id {
        Some(id) => window::run(id, |w| {
            use raw_window_handle::RawWindowHandle;
            let handle = w.window_handle().ok()?;
            match handle.as_raw() {
                RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
                RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr() as isize),
                RawWindowHandle::Xlib(h) => Some(h.window as isize),
                RawWindowHandle::Xcb(h) => Some(h.window.get() as isize),
                _ => None,
            }
        }),
        None => Task::done(None),
    })
}

pub fn bring_to_front() -> Task<Message> {
    native_window_handle().then(|hwnd| {
        if let Some(h) = hwnd {
            rc_platform::bring_window_to_front(h);
        }
        window::oldest().then(|id| match id {
            Some(id) => window::gain_focus(id),
            None => Task::none(),
        })
    })
}

pub fn show_native_context_menu(
    paths: Vec<PathBuf>,
    bg_dir: Option<PathBuf>,
    extended_verbs: bool,
) -> Task<Message> {
    native_window_handle().then(move |hwnd| {
        let Some(h) = hwnd else {
            return Task::done(Message::Backend(BackendEvent::OpenFinished(Err(
                "Native context menu unavailable on this platform".into(),
            ))));
        };
        let p = paths.clone();
        let bg = bg_dir.clone();
        Task::perform(
            async move {
                let res = tokio::task::spawn_blocking(move || {
                    rc_platform::show_native_context_menu_ex(
                        h,
                        &p,
                        bg.as_deref(),
                        0,
                        0,
                        extended_verbs,
                    )
                    .map_err(|e| e.to_string())
                })
                .await;
                match res {
                    Ok(r) => r,
                    Err(e) => Err(e.to_string()),
                }
            },
            |r| Message::Backend(BackendEvent::OpenFinished(r)),
        )
    })
}

pub fn show_native_properties(paths: Vec<PathBuf>) -> Task<Message> {
    let Some(first) = paths.into_iter().next() else {
        return Task::none();
    };
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || {
                rc_platform::show_file_properties(&first)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| e.to_string())
            .and_then(|r| r)
        },
        |r| Message::Backend(BackendEvent::OpenFinished(r)),
    )
}

pub fn start_external_drag(paths: Vec<PathBuf>) -> Task<Message> {
    Task::perform(
        async move {
            let _ = tokio::task::spawn_blocking(move || {
                rc_platform::start_external_file_drag(&paths, true)
            })
            .await;
        },
        |_| Message::Action(UiAction::Noop),
    )
}
