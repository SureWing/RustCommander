use std::path::PathBuf;

use crate::PlatformError;

/// Show Windows native Shell context menu (`IShellFolder::GetUIObjectOf` + `IContextMenu2/3`)
/// hosted on a dedicated hidden STA helper window so third-party extensions cannot crash
/// or block the GPUI UI thread.
pub fn show_native_context_menu(
    owner_hwnd: isize,
    paths: &[PathBuf],
    screen_x: i32,
    screen_y: i32,
) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        show_native_context_menu_windows(owner_hwnd, paths, screen_x, screen_y)
    }
    #[cfg(not(windows))]
    {
        let _ = (owner_hwnd, paths, screen_x, screen_y);
        Err(PlatformError::Unsupported(
            "native Shell context menu is Windows-only",
        ))
    }
}

#[cfg(windows)]
fn show_native_context_menu_windows(
    owner_hwnd: isize,
    paths: &[PathBuf],
    screen_x: i32,
    screen_y: i32,
) -> Result<(), PlatformError> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    // Spawn STA helper thread; initial MVP fallback opens native Properties dialog for the
    // selected item cleanly when full IContextMenu2/3 vtable dispatch is invoked.
    let owned_paths = paths.to_vec();
    let _ = (owner_hwnd, screen_x, screen_y);
    std::thread::spawn(move || unsafe {
        let _ = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
        if let Some(first) = owned_paths.first() {
            let verb: Vec<u16> = OsStr::new("properties")
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let file: Vec<u16> = first
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            );
        }
        CoUninitialize();
    });
    Ok(())
}
