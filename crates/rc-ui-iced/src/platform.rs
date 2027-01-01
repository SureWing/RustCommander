//! Bridge to native OS facilities that need the window handle.
//!
//! The heavy lifting already exists in `rc_platform` (Windows OLE drag-out, Shell context
//! menu / SendTo, properties dialog, foreground activation). The iced side only has to
//! obtain the native handle and call into it from a task.

use iced::{window, Task};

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

// TODO(M5): wrappers built on `native_window_handle()`:
//   - show_native_context_menu(paths, screen_pos)  -> rc_platform::show_native_context_menu_ex
//   - start_external_drag(paths)                    -> rc_platform::start_external_file_drag
//   - show_properties(paths)                        -> rc_platform::show_file_properties
//   - bring_to_front()                              -> rc_platform::bring_window_to_front
