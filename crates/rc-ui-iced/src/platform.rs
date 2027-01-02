//! Bridge to native OS facilities that need the window handle.

use std::path::PathBuf;

use iced::{window, Task};
use rc_core::PaneId;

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
            // Wayland / unsupported handle: silently skip native menu without alarming error toast.
            tracing::debug!("native context menu unavailable for current window handle");
            return Task::none();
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

pub fn show_native_properties(pane: PaneId, paths: Vec<PathBuf>) -> Task<Message> {
    let Some(first) = paths.into_iter().next() else {
        return Task::none();
    };
    let fallback_path = first.clone();
    Task::perform(
        async move {
            tokio::task::spawn_blocking(move || rc_platform::show_file_properties(&first))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))
        },
        move |res| match res {
            Ok(true) => Message::Action(UiAction::Noop),
            // `Ok(false)` means the OS has no native dialog here -> fall back to in-app modal.
            Ok(false) => Message::Backend(BackendEvent::NativePropertiesFallback {
                pane,
                path: fallback_path.clone(),
            }),
            Err(err) => Message::Backend(BackendEvent::OpenFinished(Err(err))),
        },
    )
}

/// Start an OS-native outbound file drag.
///
/// The native drag session must run on the platform UI thread:
/// * macOS needs `MainThreadMarker` (AppKit refuses to start a dragging session off-thread),
/// * Windows `DoDragDrop` blocks until the drag ends and OLE expects to be pumped by the
///   thread that owns the window.
///
/// `iced::window::run` dispatches a closure to the event-loop thread, which is exactly
/// the UI/main thread — the same trick the GPUI frontend uses via `window.defer`.
pub fn start_external_drag(paths: Vec<PathBuf>, allow_move: bool) -> Task<Message> {
    if paths.is_empty() {
        return Task::none();
    }
    start_external_drag_impl(paths, allow_move)
}

#[cfg(target_os = "macos")]
fn start_external_drag_impl(paths: Vec<PathBuf>, allow_move: bool) -> Task<Message> {
    // A cloneable channel keeps the `FnMut` closure below happy: the sender is cloned
    // per invocation instead of being moved out of the capture.
    let (tx, rx) = flume::bounded::<rc_platform::ExternalDragResult>(1);
    let drag_paths = paths.clone();
    let start: Task<Message> = window::oldest().then(move |id| match id {
        Some(id) => {
            let sender = tx.clone();
            let paths = drag_paths.clone();
            window::run(id, move |w| {
                use raw_window_handle::RawWindowHandle;
                let view = match w.window_handle().ok().map(|h| h.as_raw()) {
                    Some(RawWindowHandle::AppKit(h)) => h.ns_view.as_ptr() as isize,
                    _ => 0,
                };
                if view == 0 {
                    let _ = sender.send(rc_platform::ExternalDragResult::NotStarted);
                    return Message::Action(UiAction::Noop);
                }
                // On failure `start_external_file_drag_in_window` already reports
                // `NotStarted` through the callback, so the channel always resolves.
                let _ = rc_platform::start_external_file_drag_in_window(
                    view,
                    &paths,
                    allow_move,
                    move |r| {
                        let _ = sender.send(r);
                    },
                );
                Message::Action(UiAction::Noop)
            })
        }
        None => Task::done(Message::Action(UiAction::Noop)),
    });

    let done_paths = paths.clone();
    let finished: Task<Message> = Task::perform(
        async move {
            rx.recv_async()
                .await
                .unwrap_or(rc_platform::ExternalDragResult::Cancelled)
        },
        move |result| {
            Message::Backend(BackendEvent::ExternalDragFinished {
                result,
                paths: done_paths.clone(),
            })
        },
    );
    Task::batch([start, finished])
}

#[cfg(windows)]
fn start_external_drag_impl(paths: Vec<PathBuf>, allow_move: bool) -> Task<Message> {
    let drag_paths = paths.clone();
    let done_paths = paths.clone();
    window::oldest().then(move |id| match id {
        Some(id) => {
            let drag_paths = drag_paths.clone();
            let done_paths = done_paths.clone();
            window::run(id, move |_w| {
                // `DoDragDrop` blocks this thread until the drag finishes; running it
                // on the UI thread keeps parity with the GPUI frontend.
                let result = rc_platform::start_external_file_drag(&drag_paths, allow_move);
                Message::Backend(BackendEvent::ExternalDragFinished {
                    result,
                    paths: done_paths.clone(),
                })
            })
        }
        None => Task::done(Message::Action(UiAction::Noop)),
    })
}

#[cfg(not(any(windows, target_os = "macos")))]
fn start_external_drag_impl(_paths: Vec<PathBuf>, _allow_move: bool) -> Task<Message> {
    Task::none()
}
