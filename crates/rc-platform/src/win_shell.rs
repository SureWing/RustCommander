use std::path::{Path, PathBuf};

use crate::PlatformError;

/// Show native OS file/folder Properties window when supported.
///
/// Returns `Ok(true)` when a native OS dialog was launched, or `Ok(false)` when the caller
/// should display an in-app Properties modal instead.
pub fn show_file_properties(path: &Path) -> Result<bool, PlatformError> {
    #[cfg(windows)]
    {
        windows_impl::show_properties(path)
    }
    #[cfg(target_os = "macos")]
    {
        show_file_properties_macos(path)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = path;
        Ok(false)
    }
}

/// Show a newly created window synchronously in its target placement (`maximized` / `focus`)
/// on Windows, avoiding GPUI's initial restore-size flash. No-op on other platforms.
pub fn show_window_startup_sync(hwnd: isize, maximized: bool, focus: bool) {
    #[cfg(windows)]
    {
        windows_impl::show_window_startup_sync(hwnd, maximized, focus);
    }
    #[cfg(not(windows))]
    {
        let _ = (hwnd, maximized, focus);
    }
}

/// Idempotently maximize a macOS window to fill its screen's `visibleFrame` (excluding the menu bar
/// and Dock) without invoking AppKit's toggling `[NSWindow zoom:nil]`. No-op on other platforms.
pub fn maximize_window_macos(ns_view_raw: isize) {
    #[cfg(target_os = "macos")]
    {
        macos_impl::maximize_window(ns_view_raw);
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = ns_view_raw;
    }
}

/// Restore (if minimized) and bring an existing window to the foreground.
pub fn bring_window_to_front(hwnd: isize) {
    #[cfg(windows)]
    {
        windows_impl::bring_window_to_front(hwnd);
    }
    #[cfg(target_os = "macos")]
    {
        let _ = hwnd;
        macos_impl::bring_to_front();
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = hwnd;
    }
}

/// Outcome of an OS-native outbound file drag session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalDragResult {
    NotStarted,
    Cancelled,
    Copied,
    Moved,
    Linked,
}

/// Start an OS-native outbound file drag session (Windows OLE `DoDragDrop`).
///
/// Defaults strictly to `DROPEFFECT_COPY` so dragging into Windows Explorer on the same drive
/// copies instead of accidentally moving. Pass `allow_move = true` only when the user explicitly
/// holds `Shift`.
pub fn start_external_file_drag(paths: &[PathBuf], allow_move: bool) -> ExternalDragResult {
    #[cfg(windows)]
    {
        windows_impl::start_external_drag(paths, allow_move)
    }
    #[cfg(not(windows))]
    {
        let _ = (paths, allow_move);
        ExternalDragResult::NotStarted
    }
}

/// Start an OS-native outbound file drag session bound to a native window handle (`HWND` on
/// Windows, `NSView*` on macOS).
///
/// - On **macOS**, MUST be called on the main thread (non-blocking). Starts an AppKit
///   `NSDraggingSession` carrying `NSURL` file pasteboard writers with `Copy | Link | Delete`
///   (plus `Move` when `allow_move` is true) so files can be dragged directly to the **Dock Trash**,
///   Finder, Desktop, or other apps. Invokes `on_end` when the session completes.
/// - On **Windows**, delegates to `DoDragDrop` (blocking) and invokes `on_end` on completion.
/// - On other platforms, calls `on_end(ExternalDragResult::NotStarted)` and returns `false`.
pub fn start_external_file_drag_in_window(
    window_handle: isize,
    paths: &[PathBuf],
    allow_move: bool,
    on_end: impl FnOnce(ExternalDragResult) + Send + 'static,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        macos_impl::start_external_drag(window_handle, paths, allow_move, on_end)
    }
    #[cfg(windows)]
    {
        let _ = window_handle;
        let result = windows_impl::start_external_drag(paths, allow_move);
        on_end(result);
        !matches!(result, ExternalDragResult::NotStarted)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (window_handle, paths, allow_move);
        on_end(ExternalDragResult::NotStarted);
        false
    }
}

/// Show Windows native Shell context menu (`IContextMenu` / `IContextMenu2` / `IContextMenu3`)
/// hosted on a persistent STA thread so submenus ("Send To", 7-Zip, Notepad++, Defender, WPS, etc.)
/// render with icons and never block the GPUI UI thread.
///
/// Pass `paths` for selected items (in the same parent folder) or leave `paths` empty and pass
/// `bg_dir` to show the directory background context menu.
pub fn show_native_context_menu(
    owner_hwnd: isize,
    paths: &[PathBuf],
    screen_x: i32,
    screen_y: i32,
) -> Result<(), PlatformError> {
    show_native_context_menu_ex(owner_hwnd, paths, None, screen_x, screen_y, false)
}

/// Extended native Shell context menu entry supporting folder background menus and Shift extended verbs.
pub fn show_native_context_menu_ex(
    owner_hwnd: isize,
    paths: &[PathBuf],
    bg_dir: Option<&Path>,
    screen_x: i32,
    screen_y: i32,
    extended_verbs: bool,
) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        let _ = (owner_hwnd, screen_x, screen_y);
        windows_impl::show_context_menu(paths, bg_dir, extended_verbs)
    }
    #[cfg(not(windows))]
    {
        let _ = (
            owner_hwnd,
            paths,
            bg_dir,
            screen_x,
            screen_y,
            extended_verbs,
        );
        Err(PlatformError::Unsupported(
            "native Shell context menu is Windows-only",
        ))
    }
}

/// Show the Windows native "Send to" (`CLSID_SendToMenu`) popup directly at the cursor position.
pub fn show_native_sendto_menu(paths: &[PathBuf]) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        windows_impl::show_sendto_menu(paths)
    }
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err(PlatformError::Unsupported(
            "native Send To menu is Windows-only",
        ))
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use objc2::rc::Retained;
    use objc2::runtime::ProtocolObject;
    use objc2::{define_class, AnyThread, DefinedClass, MainThreadMarker, MainThreadOnly};
    use objc2_app_kit::{
        NSApplication, NSDragOperation, NSDraggingContext, NSDraggingFormation, NSDraggingItem,
        NSDraggingSession, NSDraggingSource, NSEvent, NSEventType, NSPasteboardWriting, NSScreen,
        NSView, NSWorkspace,
    };
    use objc2_foundation::{
        NSArray, NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL,
    };

    use super::ExternalDragResult;

    type DragEndCallback = Box<dyn FnOnce(ExternalDragResult) + Send + 'static>;

    struct DragSourceIvars {
        paths: Vec<PathBuf>,
        allow_move: bool,
        on_end: RefCell<Option<DragEndCallback>>,
    }

    thread_local! {
        // Keep active dragging source alive for the entire AppKit session.
        static ACTIVE_DRAG_SOURCES: RefCell<Vec<Retained<RcDragSource>>> =
            const { RefCell::new(Vec::new()) };
    }

    define_class!(
        // SAFETY: NSObject has no subclassing restrictions and RcDragSource has no Drop impl.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = DragSourceIvars]
        struct RcDragSource;

        unsafe impl NSObjectProtocol for RcDragSource {}

        #[allow(non_snake_case)]
        unsafe impl NSDraggingSource for RcDragSource {
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn draggingSession_sourceOperationMaskForDraggingContext(
                &self,
                _session: &NSDraggingSession,
                context: NSDraggingContext,
            ) -> NSDragOperation {
                let mut mask =
                    NSDragOperation::Copy | NSDragOperation::Link | NSDragOperation::Delete;
                if self.ivars().allow_move || context == NSDraggingContext::WithinApplication {
                    mask |= NSDragOperation::Move;
                }
                mask
            }

            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn draggingSession_endedAtPoint_operation(
                &self,
                _session: &NSDraggingSession,
                _screen_point: NSPoint,
                operation: NSDragOperation,
            ) {
                let paths = self.ivars().paths.clone();
                let cb = self.ivars().on_end.borrow_mut().take();

                if operation.contains(NSDragOperation::Delete) {
                    // Dock Trash drop returns NSDragOperationDelete; move any remaining files to Trash.
                    let remaining: Vec<PathBuf> = paths
                        .into_iter()
                        .filter(|p| std::fs::symlink_metadata(p).is_ok())
                        .collect();
                    if let Some(cb) = cb {
                        if remaining.is_empty() {
                            // Everything is already gone from the source folder.
                            cb(ExternalDragResult::Moved);
                        } else {
                            let _ = std::thread::Builder::new()
                                .name("rc-mac-trash-drop".into())
                                .spawn(move || {
                                    // Only report `Moved` when the Trash operation really
                                    // succeeded. Reporting `Moved` on failure would remove the
                                    // entries from the file list even though the files are still
                                    // in place.
                                    let result = match crate::system::trash_paths(&remaining) {
                                        Ok(()) => ExternalDragResult::Moved,
                                        Err(err) => {
                                            eprintln!(
                                                "RustCommander macOS drag-to-trash failed: {err}"
                                            );
                                            ExternalDragResult::Cancelled
                                        }
                                    };
                                    cb(result);
                                });
                        }
                    } else if !remaining.is_empty() {
                        let _ = crate::system::trash_paths(&remaining);
                    }
                } else if let Some(cb) = cb {
                    let result = if operation.contains(NSDragOperation::Move) {
                        ExternalDragResult::Moved
                    } else if operation.contains(NSDragOperation::Copy) {
                        ExternalDragResult::Copied
                    } else if operation.contains(NSDragOperation::Link) {
                        ExternalDragResult::Linked
                    } else if operation.contains(NSDragOperation::Generic) {
                        // The drop target did not report a specific operation. Derive the
                        // outcome from the files themselves: when they are gone the drop
                        // moved them, otherwise nothing happened.
                        if paths.iter().all(|p| std::fs::symlink_metadata(p).is_err()) {
                            ExternalDragResult::Moved
                        } else {
                            ExternalDragResult::Cancelled
                        }
                    } else {
                        ExternalDragResult::Cancelled
                    };
                    cb(result);
                }

                ACTIVE_DRAG_SOURCES.with(|cell| {
                    cell.borrow_mut().retain(|s| !std::ptr::eq(&**s, self));
                });
            }
        }
    );

    impl RcDragSource {
        fn new(
            mtm: MainThreadMarker,
            paths: Vec<PathBuf>,
            allow_move: bool,
            on_end: DragEndCallback,
        ) -> Retained<Self> {
            let this = Self::alloc(mtm).set_ivars(DragSourceIvars {
                paths,
                allow_move,
                on_end: RefCell::new(Some(on_end)),
            });
            unsafe { objc2::msg_send![super(this), init] }
        }
    }

    pub fn bring_to_front() {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let app = NSApplication::sharedApplication(mtm);
        #[allow(deprecated)]
        app.activateIgnoringOtherApps(true);
    }

    pub fn maximize_window(ns_view_raw: isize) {
        if ns_view_raw == 0 {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        // SAFETY: caller supplies a live AppKit `NSView*` obtained on the main thread from GPUI.
        let view: &NSView = unsafe { &*(ns_view_raw as *const NSView) };
        let Some(window) = view.window() else {
            return;
        };
        let Some(screen) = window.screen().or_else(|| NSScreen::mainScreen(mtm)) else {
            return;
        };
        window.setFrame_display(screen.visibleFrame(), true);
    }

    pub fn start_external_drag(
        ns_view_ptr: isize,
        paths: &[PathBuf],
        allow_move: bool,
        on_end: impl FnOnce(ExternalDragResult) + Send + 'static,
    ) -> bool {
        if paths.is_empty() || ns_view_ptr == 0 {
            on_end(ExternalDragResult::NotStarted);
            return false;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            on_end(ExternalDragResult::NotStarted);
            return false;
        };
        let view_ptr = ns_view_ptr as *mut NSView;
        let view: &NSView = unsafe { &*view_ptr };
        let Some(window) = view.window() else {
            on_end(ExternalDragResult::NotStarted);
            return false;
        };
        let app = NSApplication::sharedApplication(mtm);

        let loc_in_win = window.mouseLocationOutsideOfEventStream();
        let origin = view.convertPoint_fromView(loc_in_win, None);
        let cur_event = app.currentEvent();
        let drag_event: Option<Retained<NSEvent>> = match cur_event {
            Some(ev)
                if matches!(
                    ev.r#type(),
                    NSEventType::LeftMouseDown
                        | NSEventType::LeftMouseDragged
                        | NSEventType::RightMouseDown
                        | NSEventType::RightMouseDragged
                ) =>
            {
                Some(ev)
            }
            Some(ev) => NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::LeftMouseDragged,
                loc_in_win,
                ev.modifierFlags(),
                ev.timestamp(),
                window.windowNumber(),
                None,
                0,
                1,
                1.0,
            ),
            None => NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                NSEventType::LeftMouseDragged,
                loc_in_win,
                NSEvent::modifierFlags_class(),
                0.0,
                window.windowNumber(),
                None,
                0,
                1,
                1.0,
            ),
        };
        let Some(drag_event) = drag_event else {
            on_end(ExternalDragResult::NotStarted);
            return false;
        };

        let workspace = NSWorkspace::sharedWorkspace();
        let mut items: Vec<Retained<NSDraggingItem>> = Vec::with_capacity(paths.len());
        let mut valid_paths: Vec<PathBuf> = Vec::with_capacity(paths.len());
        // Only resolve individual file icons for the visible fanned stack (first 8 items)
        // so dragging hundreds of files never stalls the macOS main thread.
        let mut fallback_icon = None;
        for (i, path) in paths.iter().enumerate() {
            if std::fs::symlink_metadata(path).is_err() {
                continue;
            }
            let path_str = path.to_string_lossy();
            let ns_path = NSString::from_str(&path_str);
            let url = NSURL::fileURLWithPath(&ns_path);
            let writer: &ProtocolObject<dyn NSPasteboardWriting> = ProtocolObject::from_ref(&*url);
            let item = NSDraggingItem::initWithPasteboardWriter(NSDraggingItem::alloc(), writer);
            let icon = if i < 8 {
                let ic = workspace.iconForFile(&ns_path);
                ic.setSize(NSSize::new(32.0, 32.0));
                if fallback_icon.is_none() {
                    fallback_icon = Some(ic.clone());
                }
                ic
            } else {
                fallback_icon.clone().unwrap_or_else(|| {
                    let ic = workspace.iconForFile(&ns_path);
                    ic.setSize(NSSize::new(32.0, 32.0));
                    ic
                })
            };
            let offset = (i.min(8) as f64) * 3.0;
            let frame = NSRect::new(
                NSPoint::new(origin.x - 16.0 + offset, origin.y - 16.0 - offset),
                NSSize::new(32.0, 32.0),
            );
            unsafe {
                item.setDraggingFrame_contents(frame, Some(&*icon));
            }
            items.push(item);
            valid_paths.push(path.clone());
        }
        if items.is_empty() {
            on_end(ExternalDragResult::NotStarted);
            return false;
        }

        let ns_items = NSArray::from_retained_slice(&items);
        let source = RcDragSource::new(mtm, valid_paths, allow_move, Box::new(on_end));
        let source_proto: &ProtocolObject<dyn NSDraggingSource> =
            ProtocolObject::from_ref(&*source);
        ACTIVE_DRAG_SOURCES.with(|cell| {
            cell.borrow_mut().push(source.clone());
        });

        // `beginDraggingSessionWithItems:event:source:` returns nil when AppKit refuses to
        // start the session (for example when the view is no longer in a window). The
        // generated objc2 binding panics on a nil return, so the message is sent manually
        // and a nil session is treated as "the drag never started".
        let session: Option<Retained<NSDraggingSession>> = unsafe {
            objc2::msg_send![
                view,
                beginDraggingSessionWithItems: &*ns_items,
                event: &*drag_event,
                source: source_proto,
            ]
        };
        let Some(session) = session else {
            // The session never started: drop the source again and report the failure so
            // the caller does not wait forever for a drag result.
            ACTIVE_DRAG_SOURCES.with(|cell| {
                cell.borrow_mut().retain(|s| !std::ptr::eq(&**s, &*source));
            });
            if let Some(cb) = source.ivars().on_end.borrow_mut().take() {
                cb(ExternalDragResult::NotStarted);
            }
            return false;
        };
        session.setAnimatesToStartingPositionsOnCancelOrFail(true);
        session.setDraggingFormation(NSDraggingFormation::Pile);
        true
    }
}

#[cfg(target_os = "macos")]
fn show_file_properties_macos(path: &Path) -> Result<bool, PlatformError> {
    use std::process::Command;

    let path_str = path.to_string_lossy();
    let status = Command::new("osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "tell application \"Finder\" to open information window of (POSIX file (item 1 of argv) as alias)",
            "-e",
            "tell application \"Finder\" to activate",
            "-e",
            "end run",
            "--",
            &path_str,
        ])
        .status();
    match status {
        Ok(st) if st.success() => Ok(true),
        _ => Ok(false),
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr;
    use std::sync::{mpsc, Mutex, OnceLock};

    use windows::core::{Interface, GUID, PCSTR, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::Com::{CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Ole::OleInitialize;
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    use windows::Win32::UI::Shell::{
        IContextMenu, IContextMenu2, IContextMenu3, ILCreateFromPathW, ILFree, IShellExtInit,
        IShellFolder, SHBindToParent, SHObjectProperties, CMF_CANRENAME, CMF_EXPLORE,
        CMF_EXTENDEDVERBS, CMF_NORMAL, CMIC_MASK_PTINVOKE, CMINVOKECOMMANDINFOEX, SHOP_FILEPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DispatchMessageW,
        GetCursorPos, GetMessageW, GetSubMenu, PostMessageW, RegisterClassW, SetForegroundWindow,
        TrackPopupMenuEx, TranslateMessage, MSG, SW_SHOWNORMAL, TPM_LEFTALIGN, TPM_RETURNCMD,
        TPM_RIGHTBUTTON, WM_APP, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM, WM_MENUCHAR,
        WM_NULL, WNDCLASSW, WS_POPUP,
    };

    use crate::{strip_extended_path_prefix, PlatformError};

    const WM_SHELL_TASK: u32 = WM_APP + 1;
    const CMIC_MASK_UNICODE: u32 = 0x0000_4000;
    const CLASS_NAME: &str = "RustCommanderShellHelper";
    /// Windows Shell `CLSID_SendToMenu` = `{7BA4C740-9E81-11CF-99D3-00AA004AE837}`
    const CLSID_SEND_TO_MENU: GUID = GUID::from_u128(0x7ba4c740_9e81_11cf_99d3_00aa004ae837);

    struct PidlList(Vec<*mut ITEMIDLIST>);

    impl PidlList {
        fn new() -> Self {
            Self(Vec::new())
        }

        fn with_capacity(cap: usize) -> Self {
            Self(Vec::with_capacity(cap))
        }

        fn push(&mut self, pidl: *mut ITEMIDLIST) {
            self.0.push(pidl);
        }

        fn is_empty(&self) -> bool {
            self.0.is_empty()
        }
    }

    impl Drop for PidlList {
        fn drop(&mut self) {
            for pidl in self.0.drain(..) {
                unsafe {
                    ILFree(Some(pidl));
                }
            }
        }
    }

    enum ShellTask {
        Properties(PathBuf),
        ContextMenu {
            paths: Vec<PathBuf>,
            bg_dir: Option<PathBuf>,
            extended_verbs: bool,
        },
        SendToMenu {
            paths: Vec<PathBuf>,
        },
    }

    struct WorkerHandle {
        hwnd: isize,
    }

    thread_local! {
        static ACTIVE_CM2: RefCell<Option<IContextMenu2>> = const { RefCell::new(None) };
        static ACTIVE_CM3: RefCell<Option<IContextMenu3>> = const { RefCell::new(None) };
    }

    static TASK_QUEUE: OnceLock<Mutex<VecDeque<ShellTask>>> = OnceLock::new();
    static WORKER: OnceLock<Option<WorkerHandle>> = OnceLock::new();

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn pop_next_task() -> Option<ShellTask> {
        TASK_QUEUE
            .get()
            .and_then(|q| q.lock().ok().and_then(|mut g| g.pop_front()))
    }

    fn parents_match(expected: &Option<String>, current: &Option<String>) -> bool {
        matches!((expected, current), (Some(a), Some(b)) if a == b)
    }

    unsafe extern "system" fn helper_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            thread_local! {
                static IN_TASK: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
            }
            if msg == WM_SHELL_TASK {
                // Prevent re-entrant modal menu loops from corrupting ACTIVE_CM2/ACTIVE_CM3.
                // Do not re-post WM_SHELL_TASK here (that causes a 100% CPU tight spin loop);
                // the outer `while` loop drains any newly queued tasks when the current one exits.
                if IN_TASK.with(|f| f.get()) {
                    return LRESULT(0);
                }
                struct InTaskGuard;
                impl Drop for InTaskGuard {
                    fn drop(&mut self) {
                        IN_TASK.with(|f| f.set(false));
                    }
                }
                IN_TASK.with(|f| f.set(true));
                let _guard = InTaskGuard;
                while let Some(task) = pop_next_task() {
                    match task {
                        ShellTask::Properties(p) => run_properties(p),
                        ShellTask::ContextMenu {
                            paths,
                            bg_dir,
                            extended_verbs,
                        } => run_context_menu(hwnd, &paths, bg_dir.as_deref(), extended_verbs),
                        ShellTask::SendToMenu { paths } => run_sendto_menu(hwnd, &paths),
                    }
                }
                return LRESULT(0);
            }

            if matches!(
                msg,
                WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
            ) {
                let cm3_opt = ACTIVE_CM3.with(|cell| cell.borrow().clone());
                if let Some(cm3) = cm3_opt {
                    let mut res = LRESULT(0);
                    if cm3
                        .HandleMenuMsg2(msg, wparam, lparam, Some(&mut res))
                        .is_ok()
                    {
                        if matches!(msg, WM_MENUCHAR | WM_DRAWITEM | WM_MEASUREITEM) {
                            return res;
                        }
                        return LRESULT(0);
                    }
                }
                let cm2_opt = ACTIVE_CM2.with(|cell| cell.borrow().clone());
                if let Some(cm2) = cm2_opt {
                    if cm2.HandleMenuMsg(msg, wparam, lparam).is_ok() {
                        return LRESULT(0);
                    }
                }
            }

            DefWindowProcW(hwnd, msg, wparam, lparam)
        }))
        .unwrap_or(LRESULT(0))
    }

    unsafe fn run_properties(path: PathBuf) {
        let normalized = strip_extended_path_prefix(&path.to_string_lossy());
        let wide = to_wide(&normalized);
        let _ = SHObjectProperties(None, SHOP_FILEPATH, PCWSTR(wide.as_ptr()), PCWSTR::null());
    }

    unsafe fn run_context_menu(
        hwnd: HWND,
        paths: &[PathBuf],
        bg_dir: Option<&Path>,
        extended_verbs: bool,
    ) {
        let mut owned_pidls = PidlList::new();
        let cm_res: Option<IContextMenu> = if !paths.is_empty() {
            // Bind to parent folder using the first item and only include siblings sharing the same parent.
            let mut parent_folder: Option<IShellFolder> = None;
            let mut expected_parent: Option<Option<String>> = None;
            let mut child_ptrs: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
            for p in paths {
                let norm = strip_extended_path_prefix(&p.to_string_lossy());
                let cur_parent = Path::new(&norm)
                    .parent()
                    .map(|pr| pr.to_string_lossy().to_lowercase());
                if let Some(ref exp) = expected_parent {
                    if !parents_match(exp, &cur_parent) {
                        continue;
                    }
                }
                let wide = to_wide(&norm);
                let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
                if pidl.is_null() {
                    continue;
                }
                let mut child_ptr: *mut ITEMIDLIST = ptr::null_mut();
                if parent_folder.is_none() {
                    if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child_ptr)) {
                        parent_folder = Some(folder);
                        expected_parent = Some(cur_parent);
                        child_ptrs.push(child_ptr);
                    }
                } else if SHBindToParent::<IShellFolder>(pidl, Some(&mut child_ptr)).is_ok() {
                    child_ptrs.push(child_ptr);
                }
                owned_pidls.push(pidl);
            }
            if let Some(folder) = parent_folder {
                if !child_ptrs.is_empty() {
                    folder
                        .GetUIObjectOf::<IContextMenu>(hwnd, &child_ptrs, None)
                        .ok()
                } else {
                    None
                }
            } else {
                None
            }
        } else if let Some(dir) = bg_dir {
            let norm = strip_extended_path_prefix(&dir.to_string_lossy());
            let wide = to_wide(&norm);
            let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
            if !pidl.is_null() {
                owned_pidls.push(pidl);
                if let Ok(desktop) = windows::Win32::UI::Shell::SHGetDesktopFolder() {
                    let folder: Option<IShellFolder> = desktop.BindToObject(pidl, None).ok();
                    folder.and_then(|f| f.CreateViewObject::<IContextMenu>(hwnd).ok())
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };

        if let Some(cm) = cm_res {
            if let Ok(hmenu) = CreatePopupMenu() {
                let mut cm_flags = CMF_NORMAL | CMF_EXPLORE | CMF_CANRENAME;
                if extended_verbs {
                    cm_flags |= CMF_EXTENDEDVERBS;
                }
                if cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, cm_flags).is_ok() {
                    ACTIVE_CM2.with(|c| *c.borrow_mut() = cm.cast::<IContextMenu2>().ok());
                    ACTIVE_CM3.with(|c| *c.borrow_mut() = cm.cast::<IContextMenu3>().ok());

                    let mut pt = POINT::default();
                    let _ = GetCursorPos(&mut pt);
                    let _ = SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenuEx(
                        hmenu,
                        (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN).0,
                        pt.x,
                        pt.y,
                        hwnd,
                        None,
                    );
                    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                    ACTIVE_CM3.with(|c| *c.borrow_mut() = None);
                    ACTIVE_CM2.with(|c| *c.borrow_mut() = None);
                    if cmd.0 > 0 {
                        let verb_id = (cmd.0 - 1) as usize;
                        let ici = CMINVOKECOMMANDINFOEX {
                            cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                            fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE,
                            hwnd,
                            lpVerb: PCSTR(verb_id as *const u8),
                            lpParameters: PCSTR::null(),
                            lpDirectory: PCSTR::null(),
                            nShow: SW_SHOWNORMAL.0,
                            dwHotKey: 0,
                            hIcon: Default::default(),
                            lpTitle: PCSTR::null(),
                            lpVerbW: PCWSTR(verb_id as *const u16),
                            lpParametersW: PCWSTR::null(),
                            lpDirectoryW: PCWSTR::null(),
                            lpTitleW: PCWSTR::null(),
                            ptInvoke: pt,
                        };
                        let _ = cm.InvokeCommand(&ici as *const _ as *const _);
                    }
                }
                let _ = DestroyMenu(hmenu);
            }
        }
    }

    unsafe fn run_sendto_menu(hwnd: HWND, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let mut owned_pidls = PidlList::new();
        let mut parent_folder: Option<IShellFolder> = None;
        let mut expected_parent: Option<Option<String>> = None;
        let mut child_ptrs: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for p in paths {
            let norm = strip_extended_path_prefix(&p.to_string_lossy());
            let cur_parent = Path::new(&norm)
                .parent()
                .map(|pr| pr.to_string_lossy().to_lowercase());
            if let Some(ref exp) = expected_parent {
                if !parents_match(exp, &cur_parent) {
                    continue;
                }
            }
            let wide = to_wide(&norm);
            let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
            if pidl.is_null() {
                continue;
            }
            let mut child_ptr: *mut ITEMIDLIST = ptr::null_mut();
            if parent_folder.is_none() {
                if let Ok(folder) = SHBindToParent::<IShellFolder>(pidl, Some(&mut child_ptr)) {
                    parent_folder = Some(folder);
                    expected_parent = Some(cur_parent);
                    child_ptrs.push(child_ptr);
                }
            } else if SHBindToParent::<IShellFolder>(pidl, Some(&mut child_ptr)).is_ok() {
                child_ptrs.push(child_ptr);
            }
            owned_pidls.push(pidl);
        }

        if let Some(folder) = parent_folder {
            if !child_ptrs.is_empty() {
                if let Ok(data_obj) = folder.GetUIObjectOf::<IDataObject>(hwnd, &child_ptrs, None) {
                    if let Ok(cm) = CoCreateInstance::<_, IContextMenu>(
                        &CLSID_SEND_TO_MENU,
                        None,
                        CLSCTX_INPROC_SERVER,
                    ) {
                        if let Ok(ext_init) = cm.cast::<IShellExtInit>() {
                            let _ = ext_init.Initialize(None, Some(&data_obj), None);
                        }
                        if let Ok(hmenu) = CreatePopupMenu() {
                            if cm.QueryContextMenu(hmenu, 0, 1, 0x7FFF, CMF_NORMAL).is_ok() {
                                let cm2 = cm.cast::<IContextMenu2>().ok();
                                let cm3 = cm.cast::<IContextMenu3>().ok();
                                ACTIVE_CM2.with(|c| *c.borrow_mut() = cm2.clone());
                                ACTIVE_CM3.with(|c| *c.borrow_mut() = cm3.clone());

                                // CLSID_SendToMenu inserts a single popup item whose submenu holds all targets.
                                let sub = GetSubMenu(hmenu, 0);
                                let target_menu = if sub.0.is_null() { hmenu } else { sub };
                                if let Some(ref c3) = cm3 {
                                    let mut res = LRESULT(0);
                                    let _ = c3.HandleMenuMsg2(
                                        WM_INITMENUPOPUP,
                                        WPARAM(target_menu.0 as usize),
                                        LPARAM(0),
                                        Some(&mut res),
                                    );
                                } else if let Some(ref c2) = cm2 {
                                    let _ = c2.HandleMenuMsg(
                                        WM_INITMENUPOPUP,
                                        WPARAM(target_menu.0 as usize),
                                        LPARAM(0),
                                    );
                                }

                                let mut pt = POINT::default();
                                let _ = GetCursorPos(&mut pt);
                                let _ = SetForegroundWindow(hwnd);
                                let cmd = TrackPopupMenuEx(
                                    target_menu,
                                    (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_LEFTALIGN).0,
                                    pt.x,
                                    pt.y,
                                    hwnd,
                                    None,
                                );
                                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
                                ACTIVE_CM3.with(|c| *c.borrow_mut() = None);
                                ACTIVE_CM2.with(|c| *c.borrow_mut() = None);
                                if cmd.0 > 0 {
                                    let verb_id = (cmd.0 - 1) as usize;
                                    let ici = CMINVOKECOMMANDINFOEX {
                                        cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                                        fMask: CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE,
                                        hwnd,
                                        lpVerb: PCSTR(verb_id as *const u8),
                                        lpParameters: PCSTR::null(),
                                        lpDirectory: PCSTR::null(),
                                        nShow: SW_SHOWNORMAL.0,
                                        dwHotKey: 0,
                                        hIcon: Default::default(),
                                        lpTitle: PCSTR::null(),
                                        lpVerbW: PCWSTR(verb_id as *const u16),
                                        lpParametersW: PCWSTR::null(),
                                        lpDirectoryW: PCWSTR::null(),
                                        lpTitleW: PCWSTR::null(),
                                        ptInvoke: pt,
                                    };
                                    let _ = cm.InvokeCommand(&ici as *const _ as *const _);
                                }
                            }
                            let _ = DestroyMenu(hmenu);
                        }
                    }
                }
            }
        }
    }

    fn ensure_worker() -> Option<HWND> {
        let worker = WORKER.get_or_init(|| {
            let (tx, rx) = mpsc::sync_channel::<Option<isize>>(1);
            std::thread::Builder::new()
                .name("rc-win-shell".to_string())
                .spawn(move || unsafe {
                    let _ = OleInitialize(None);
                    let class_w = to_wide(CLASS_NAME);
                    let hinstance = GetModuleHandleW(None).unwrap_or_default();
                    let wc = WNDCLASSW {
                        lpfnWndProc: Some(helper_wnd_proc),
                        hInstance: hinstance.into(),
                        lpszClassName: PCWSTR(class_w.as_ptr()),
                        ..Default::default()
                    };
                    let _ = RegisterClassW(&wc);
                    // Hidden top-level WS_POPUP owner window (not HWND_MESSAGE) allows
                    // SetForegroundWindow + TrackPopupMenuEx to dismiss cleanly on outside click.
                    let hwnd = CreateWindowExW(
                        Default::default(),
                        PCWSTR(class_w.as_ptr()),
                        PCWSTR::null(),
                        WS_POPUP,
                        0,
                        0,
                        0,
                        0,
                        None,
                        None,
                        Some(hinstance.into()),
                        None,
                    );
                    let Ok(hwnd) = hwnd else {
                        let _ = tx.send(None);
                        return;
                    };
                    let _ = tx.send(Some(hwnd.0 as isize));
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                })
                .ok()?;
            rx.recv().ok().flatten().map(|hwnd| WorkerHandle { hwnd })
        });
        worker.as_ref().map(|w| HWND(w.hwnd as *mut _))
    }

    fn enqueue(task: ShellTask) -> Result<bool, PlatformError> {
        let queue = TASK_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
        let Some(hwnd) = ensure_worker() else {
            return Ok(false);
        };
        if let Ok(mut guard) = queue.lock() {
            guard.push_back(task);
        }
        unsafe {
            PostMessageW(Some(hwnd), WM_SHELL_TASK, WPARAM(0), LPARAM(0)).map_err(|e| {
                PlatformError::Io(std::io::Error::other(format!("PostMessageW failed: {e}")))
            })?;
        }
        Ok(true)
    }

    pub fn show_properties(path: &Path) -> Result<bool, PlatformError> {
        enqueue(ShellTask::Properties(path.to_path_buf()))
    }

    pub fn show_context_menu(
        paths: &[PathBuf],
        bg_dir: Option<&Path>,
        extended_verbs: bool,
    ) -> Result<(), PlatformError> {
        let _ = enqueue(ShellTask::ContextMenu {
            paths: paths.to_vec(),
            bg_dir: bg_dir.map(Path::to_path_buf),
            extended_verbs,
        })?;
        Ok(())
    }

    pub fn show_sendto_menu(paths: &[PathBuf]) -> Result<(), PlatformError> {
        let _ = enqueue(ShellTask::SendToMenu {
            paths: paths.to_vec(),
        })?;
        Ok(())
    }

    pub fn show_window_startup_sync(hwnd_raw: isize, maximized: bool, focus: bool) {
        use windows::Win32::UI::WindowsAndMessaging::{
            GetWindowPlacement, SetForegroundWindow, SetWindowPlacement, ShowWindow,
            SW_SHOWMAXIMIZED, SW_SHOWNOACTIVATE, SW_SHOWNORMAL, WINDOWPLACEMENT,
        };
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut _);
        let cmd = if maximized {
            SW_SHOWMAXIMIZED
        } else if focus {
            SW_SHOWNORMAL
        } else {
            SW_SHOWNOACTIVATE
        };
        unsafe {
            let mut wp = WINDOWPLACEMENT {
                length: std::mem::size_of::<WINDOWPLACEMENT>() as u32,
                ..Default::default()
            };
            if GetWindowPlacement(hwnd, &mut wp).is_ok() {
                wp.showCmd = cmd.0 as u32;
                let _ = SetWindowPlacement(hwnd, &wp);
            } else {
                let _ = ShowWindow(hwnd, cmd);
            }
            if focus {
                let _ = SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn bring_window_to_front(hwnd_raw: isize) {
        use windows::Win32::UI::WindowsAndMessaging::{
            IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE,
        };
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = HWND(hwnd_raw as *mut _);
        unsafe {
            if IsIconic(hwnd).as_bool() {
                let _ = ShowWindow(hwnd, SW_RESTORE);
            }
            let _ = SetForegroundWindow(hwnd);
        }
    }

    pub fn start_external_drag(paths: &[PathBuf], allow_move: bool) -> super::ExternalDragResult {
        use super::ExternalDragResult;
        use windows::core::{implement, BOOL, HRESULT};
        use windows::Win32::Foundation::{
            DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_OK,
        };
        use windows::Win32::System::Com::IBindCtx;
        use windows::Win32::System::Ole::{
            DoDragDrop, IDropSource, IDropSource_Impl, OleUninitialize, DROPEFFECT,
            DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_MOVE, DROPEFFECT_NONE,
        };
        use windows::Win32::System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS};
        use windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture;
        use windows::Win32::UI::Shell::{BHID_DataObject, SHCreateShellItemArrayFromIDLists};

        #[implement(IDropSource)]
        struct ShellDropSource;

        #[allow(non_snake_case)]
        impl IDropSource_Impl for ShellDropSource_Impl {
            fn QueryContinueDrag(
                &self,
                fescapepressed: BOOL,
                grfkeystate: MODIFIERKEYS_FLAGS,
            ) -> HRESULT {
                if fescapepressed.as_bool() {
                    return DRAGDROP_S_CANCEL;
                }
                if (grfkeystate.0 & MK_LBUTTON.0) == 0 {
                    return DRAGDROP_S_DROP;
                }
                S_OK
            }

            fn GiveFeedback(&self, _dweffect: DROPEFFECT) -> HRESULT {
                DRAGDROP_S_USEDEFAULTCURSORS
            }
        }

        if paths.is_empty() {
            return ExternalDragResult::NotStarted;
        }

        unsafe {
            let ole_hr = OleInitialize(None);
            // In `windows` 0.61, `OleInitialize` returns `Ok(())` for both `S_OK` and `S_FALSE`.
            if ole_hr.is_err() {
                return ExternalDragResult::NotStarted;
            }
            struct OleGuard(bool);
            impl Drop for OleGuard {
                fn drop(&mut self) {
                    if self.0 {
                        unsafe {
                            OleUninitialize();
                        }
                    }
                }
            }
            let _ole_guard = OleGuard(true);

            let mut owned_pidls = PidlList::with_capacity(paths.len());
            let mut const_pidls: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
            let mut parent_folder: Option<IShellFolder> = None;
            let mut expected_parent: Option<Option<String>> = None;
            let mut all_same_parent = true;
            let mut child_ptrs: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());

            for p in paths {
                let norm = strip_extended_path_prefix(&p.to_string_lossy());
                let cur_parent = Path::new(&norm)
                    .parent()
                    .map(|pr| pr.to_string_lossy().to_lowercase());
                let wide = to_wide(&norm);
                let pidl = ILCreateFromPathW(PCWSTR(wide.as_ptr()));
                if pidl.is_null() {
                    continue;
                }
                if all_same_parent {
                    if let Some(ref exp) = expected_parent {
                        if !parents_match(exp, &cur_parent) {
                            all_same_parent = false;
                        }
                    }
                }
                if all_same_parent {
                    let mut child_ptr: *mut ITEMIDLIST = ptr::null_mut();
                    if parent_folder.is_none() {
                        if let Ok(folder) =
                            SHBindToParent::<IShellFolder>(pidl, Some(&mut child_ptr))
                        {
                            parent_folder = Some(folder);
                            expected_parent = Some(cur_parent);
                            child_ptrs.push(child_ptr);
                        } else {
                            all_same_parent = false;
                        }
                    } else if SHBindToParent::<IShellFolder>(pidl, Some(&mut child_ptr)).is_ok() {
                        child_ptrs.push(child_ptr);
                    } else {
                        all_same_parent = false;
                    }
                }
                owned_pidls.push(pidl);
                const_pidls.push(pidl as *const ITEMIDLIST);
            }

            if owned_pidls.is_empty() {
                return ExternalDragResult::NotStarted;
            }

            let data_obj: Option<IDataObject> = if all_same_parent && !child_ptrs.is_empty() {
                parent_folder.as_ref().and_then(|f| {
                    f.GetUIObjectOf::<IDataObject>(HWND::default(), &child_ptrs, None)
                        .ok()
                })
            } else {
                None
            }
            .or_else(|| {
                SHCreateShellItemArrayFromIDLists(&const_pidls)
                    .ok()
                    .and_then(|arr| {
                        arr.BindToHandler::<_, IDataObject>(None::<&IBindCtx>, &BHID_DataObject)
                            .ok()
                    })
            });

            if let Some(data_obj) = data_obj {
                let _ = ReleaseCapture();
                let drop_source: IDropSource = ShellDropSource.into();
                let allowed = if allow_move {
                    DROPEFFECT(DROPEFFECT_COPY.0 | DROPEFFECT_MOVE.0)
                } else {
                    DROPEFFECT_COPY
                };
                let mut final_effect = DROPEFFECT_NONE;
                let hr = DoDragDrop(&data_obj, &drop_source, allowed, &mut final_effect);
                if hr == DRAGDROP_S_DROP && final_effect != DROPEFFECT_NONE {
                    if (final_effect.0 & DROPEFFECT_MOVE.0) != 0 {
                        ExternalDragResult::Moved
                    } else if (final_effect.0 & DROPEFFECT_LINK.0) != 0 {
                        ExternalDragResult::Linked
                    } else {
                        ExternalDragResult::Copied
                    }
                } else {
                    ExternalDragResult::Cancelled
                }
            } else {
                ExternalDragResult::NotStarted
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::strip_extended_path_prefix;

    #[test]
    fn strip_extended_path_prefix_handles_classic_and_unc() {
        assert_eq!(
            strip_extended_path_prefix(r"\\?\C:\Users\test"),
            r"C:\Users\test"
        );
        assert_eq!(
            strip_extended_path_prefix(r"\\?\UNC\server\share\dir"),
            r"\\server\share\dir"
        );
        assert_eq!(strip_extended_path_prefix(r"D:\plain"), r"D:\plain");
    }
}
