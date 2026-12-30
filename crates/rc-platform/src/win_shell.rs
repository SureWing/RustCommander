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
        show_file_properties_windows(path)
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

/// Show Windows native Shell context menu / Properties dialog hosted on a persistent STA thread
/// so modeless Explorer property sheets remain alive and never block the GPUI UI thread.
pub fn show_native_context_menu(
    owner_hwnd: isize,
    paths: &[PathBuf],
    screen_x: i32,
    screen_y: i32,
) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        let _ = (owner_hwnd, screen_x, screen_y);
        if let Some(first) = paths.first() {
            let _ = show_file_properties_windows(first)?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (owner_hwnd, paths, screen_x, screen_y);
        Err(PlatformError::Unsupported(
            "native Shell context menu is Windows-only",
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
fn show_file_properties_windows(path: &Path) -> Result<bool, PlatformError> {
    use std::collections::VecDeque;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use std::sync::{mpsc, Mutex, OnceLock};

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Ole::OleInitialize;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, PostMessageW,
        RegisterClassW, TranslateMessage, MSG, WM_APP, WNDCLASSW,
    };

    const SHOP_FILEPATH: u32 = 0x0000_0002;
    const WM_SHOW_PROPS: u32 = WM_APP + 1;
    const HWND_MESSAGE_RAW: HWND = -3isize as HWND;
    const CLASS_NAME: &str = "RustCommanderPropsHelper";

    #[link(name = "shell32")]
    extern "system" {
        fn SHObjectProperties(
            hwnd: HWND,
            shop_object_type: u32,
            psz_object_name: *const u16,
            psz_property_page: *const u16,
        ) -> i32;
    }

    struct WinPropsWorker {
        hwnd: isize,
    }

    static PROPS_QUEUE: OnceLock<Mutex<VecDeque<PathBuf>>> = OnceLock::new();
    static WORKER: OnceLock<Option<WinPropsWorker>> = OnceLock::new();

    unsafe extern "system" fn props_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_SHOW_PROPS {
            let pending = PROPS_QUEUE
                .get()
                .and_then(|q| q.lock().ok().map(|mut g| g.drain(..).collect::<Vec<_>>()))
                .unwrap_or_default();
            for p in pending {
                let normalized = strip_extended_path_prefix(&p.to_string_lossy());
                let wide: Vec<u16> = OsStr::new(&normalized)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let _ =
                    SHObjectProperties(ptr::null_mut(), SHOP_FILEPATH, wide.as_ptr(), ptr::null());
            }
            return 0;
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    let queue = PROPS_QUEUE.get_or_init(|| Mutex::new(VecDeque::new()));
    let worker = WORKER.get_or_init(|| {
        let (tx, rx) = mpsc::sync_channel::<Option<isize>>(1);
        std::thread::Builder::new()
            .name("rc-win-props".to_string())
            .spawn(move || unsafe {
                let _ = OleInitialize(ptr::null());
                let class_w: Vec<u16> = OsStr::new(CLASS_NAME)
                    .encode_wide()
                    .chain(std::iter::once(0))
                    .collect();
                let empty_w: [u16; 1] = [0];
                let hinstance = GetModuleHandleW(ptr::null());
                let mut wc: WNDCLASSW = std::mem::zeroed();
                wc.lpfnWndProc = Some(props_wnd_proc);
                wc.hInstance = hinstance;
                wc.lpszClassName = class_w.as_ptr();
                let _ = RegisterClassW(&wc);

                let hwnd = CreateWindowExW(
                    0,
                    class_w.as_ptr(),
                    empty_w.as_ptr(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE_RAW,
                    ptr::null_mut(),
                    hinstance,
                    ptr::null(),
                );
                if hwnd.is_null() {
                    let _ = tx.send(None);
                    return;
                }
                let _ = tx.send(Some(hwnd as isize));

                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&mut msg, ptr::null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            })
            .ok()?;

        rx.recv().ok().flatten().map(|hwnd| WinPropsWorker { hwnd })
    });

    let Some(worker) = worker.as_ref() else {
        return Ok(false);
    };
    if let Ok(mut guard) = queue.lock() {
        guard.push_back(path.to_path_buf());
    }
    let posted = unsafe { PostMessageW(worker.hwnd as HWND, WM_SHOW_PROPS, 0, 0) };
    Ok(posted != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_extended_path_prefix_handles_standard_and_unc() {
        assert_eq!(
            strip_extended_path_prefix(r"\\?\D:\Work\demo.txt"),
            r"D:\Work\demo.txt"
        );
        assert_eq!(
            strip_extended_path_prefix(r"\\?\UNC\server\share\a.txt"),
            r"\\server\share\a.txt"
        );
        assert_eq!(strip_extended_path_prefix("/tmp/demo"), "/tmp/demo");
    }
}
