use std::path::{Path, PathBuf};

use crate::PlatformError;

/// Strip Windows extended-length path prefixes (`\\?\` / `\\?\UNC\`) for shell APIs that expect
/// classic Win32 paths.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
fn strip_extended_path_prefix(raw: &str) -> String {
    if let Some(rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = raw.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        raw.to_string()
    }
}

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

/// Outcome of an OS-native outbound file drag session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalDragResult {
    NotStarted,
    Cancelled,
    Copied,
    Moved,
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
    use windows::Win32::System::Com::{
        CoCreateInstance, CoTaskMemFree, IDataObject, CLSCTX_INPROC_SERVER,
    };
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
        TrackPopupMenuEx, TranslateMessage, HWND_MESSAGE, MSG, SW_SHOWNORMAL, TPM_LEFTALIGN,
        TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_DRAWITEM, WM_INITMENUPOPUP, WM_MEASUREITEM,
        WM_MENUCHAR, WNDCLASSW,
    };

    use super::strip_extended_path_prefix;
    use crate::PlatformError;

    const WM_SHELL_TASK: u32 = WM_APP + 1;
    const CMIC_MASK_UNICODE: u32 = 0x0000_4000;
    const CLASS_NAME: &str = "RustCommanderShellHelper";
    /// Windows Shell `CLSID_SendToMenu` = `{7BA4C740-9E81-11CF-99D3-00AA004AE837}`
    const CLSID_SEND_TO_MENU: GUID = GUID::from_u128(0x7ba4c740_9e81_11cf_99d3_00aa004ae837);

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
                if IN_TASK.with(|f| f.get()) {
                    let _ = PostMessageW(Some(hwnd), WM_SHELL_TASK, WPARAM(0), LPARAM(0));
                    return LRESULT(0);
                }
                IN_TASK.with(|f| f.set(true));
                let pending = TASK_QUEUE
                    .get()
                    .and_then(|q| q.lock().ok().map(|mut g| g.drain(..).collect::<Vec<_>>()))
                    .unwrap_or_default();
                for task in pending {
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
                IN_TASK.with(|f| f.set(false));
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
                        if msg == WM_MENUCHAR {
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
        let mut owned_pidls: Vec<*mut ITEMIDLIST> = Vec::new();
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
                    if &cur_parent != exp {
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
                let mut _child: *mut ITEMIDLIST = ptr::null_mut();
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

        for pidl in owned_pidls {
            ILFree(Some(pidl));
        }
        // Satisfy unused import guard on some feature combinations.
        let _ = CoTaskMemFree;
    }

    unsafe fn run_sendto_menu(hwnd: HWND, paths: &[PathBuf]) {
        if paths.is_empty() {
            return;
        }
        let mut owned_pidls: Vec<*mut ITEMIDLIST> = Vec::new();
        let mut parent_folder: Option<IShellFolder> = None;
        let mut expected_parent: Option<Option<String>> = None;
        let mut child_ptrs: Vec<*const ITEMIDLIST> = Vec::with_capacity(paths.len());
        for p in paths {
            let norm = strip_extended_path_prefix(&p.to_string_lossy());
            let cur_parent = Path::new(&norm)
                .parent()
                .map(|pr| pr.to_string_lossy().to_lowercase());
            if let Some(ref exp) = expected_parent {
                if &cur_parent != exp {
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

                                ACTIVE_CM3.with(|c| *c.borrow_mut() = None);
                                ACTIVE_CM2.with(|c| *c.borrow_mut() = None);
                            }
                            let _ = DestroyMenu(hmenu);
                        }
                    }
                }
            }
        }

        for pidl in owned_pidls {
            ILFree(Some(pidl));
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
                    let hwnd = CreateWindowExW(
                        Default::default(),
                        PCWSTR(class_w.as_ptr()),
                        PCWSTR::null(),
                        Default::default(),
                        0,
                        0,
                        0,
                        0,
                        Some(HWND_MESSAGE),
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
            let _ = PostMessageW(Some(hwnd), WM_SHELL_TASK, WPARAM(0), LPARAM(0));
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

    pub fn start_external_drag(paths: &[PathBuf], allow_move: bool) -> super::ExternalDragResult {
        use super::ExternalDragResult;
        use windows::core::{implement, BOOL, HRESULT};
        use windows::Win32::Foundation::{
            DRAGDROP_S_CANCEL, DRAGDROP_S_DROP, DRAGDROP_S_USEDEFAULTCURSORS, S_FALSE, S_OK,
        };
        use windows::Win32::System::Com::IBindCtx;
        use windows::Win32::System::Ole::{
            DoDragDrop, IDropSource, IDropSource_Impl, OleUninitialize, DROPEFFECT,
            DROPEFFECT_COPY, DROPEFFECT_MOVE, DROPEFFECT_NONE,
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

            let mut owned_pidls: Vec<*mut ITEMIDLIST> = Vec::with_capacity(paths.len());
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
                        if &cur_parent != exp {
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

            let result = if let Some(data_obj) = data_obj {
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
                    } else {
                        ExternalDragResult::Copied
                    }
                } else {
                    ExternalDragResult::Cancelled
                }
            } else {
                ExternalDragResult::NotStarted
            };

            for pidl in owned_pidls {
                ILFree(Some(pidl));
            }
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::strip_extended_path_prefix;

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
