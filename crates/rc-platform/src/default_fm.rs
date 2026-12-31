use std::path::Path;

use crate::PlatformError;

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MACOS_BUNDLE_ID: &str = "com.rustcommander.app";
#[cfg_attr(not(windows), allow(dead_code))]
const WIN_VERB_NAME: &str = "RustCommander";
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
const LINUX_DESKTOP_FILE: &str = "rust-commander.desktop";

/// Returns whether RustCommander is currently registered as the user's default folder handler.
pub fn is_default_file_manager() -> bool {
    #[cfg(windows)]
    {
        windows_impl::is_default()
    }
    #[cfg(target_os = "macos")]
    {
        macos_impl::is_default()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::is_default()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        false
    }
}

/// Register RustCommander as the current user's default folder handler (no admin required).
pub fn set_default_file_manager(exe_path: &Path) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        windows_impl::set_default(exe_path)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = exe_path;
        macos_impl::set_default()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::set_default(exe_path)
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = exe_path;
        Err(PlatformError::Unsupported(
            "default file manager registration is unsupported on this platform",
        ))
    }
}

/// Restore the operating system's default folder handler for the current user.
pub fn restore_default_file_manager() -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        windows_impl::restore_default()
    }
    #[cfg(target_os = "macos")]
    {
        macos_impl::restore_default()
    }
    #[cfg(target_os = "linux")]
    {
        linux_impl::restore_default()
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        Err(PlatformError::Unsupported(
            "default file manager restore is unsupported on this platform",
        ))
    }
}

#[cfg(windows)]
mod windows_impl {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr;

    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegDeleteTreeW, RegDeleteValueW, RegOpenKeyExW,
        RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_WRITE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };

    use super::WIN_VERB_NAME;
    use crate::PlatformError;

    const DIR_SHELL: &str = r"Software\Classes\Directory\shell";
    const DRIVE_SHELL: &str = r"Software\Classes\Drive\shell";

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn strip_long_prefix(s: &str) -> String {
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            format!(r"\\{rest}")
        } else if let Some(rest) = s.strip_prefix(r"\\?\") {
            rest.to_string()
        } else {
            s.to_string()
        }
    }

    fn query_default_value(subkey: &str) -> Option<String> {
        unsafe {
            let subkey_w = to_wide(subkey);
            let mut hkey: HKEY = ptr::null_mut();
            if RegOpenKeyExW(HKEY_CURRENT_USER, subkey_w.as_ptr(), 0, KEY_READ, &mut hkey)
                != ERROR_SUCCESS
            {
                return None;
            }
            let mut buf = vec![0u16; 260];
            let mut byte_len = (buf.len() * 2) as u32;
            let mut val_type = 0u32;
            let status = RegQueryValueExW(
                hkey,
                ptr::null(),
                ptr::null_mut(),
                &mut val_type,
                buf.as_mut_ptr() as *mut u8,
                &mut byte_len,
            );
            RegCloseKey(hkey);
            if status != ERROR_SUCCESS || val_type != REG_SZ {
                return None;
            }
            let u16_len = (byte_len as usize / 2).min(buf.len());
            let slice = &buf[..u16_len];
            let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
            Some(String::from_utf16_lossy(&slice[..end]))
        }
    }

    fn set_default_value(subkey: &str, value: &str) -> Result<(), PlatformError> {
        unsafe {
            let subkey_w = to_wide(subkey);
            let val_w = to_wide(value);
            let mut hkey: HKEY = ptr::null_mut();
            let mut disp = 0u32;
            let st = RegCreateKeyExW(
                HKEY_CURRENT_USER,
                subkey_w.as_ptr(),
                0,
                ptr::null_mut(),
                REG_OPTION_NON_VOLATILE,
                KEY_WRITE,
                ptr::null(),
                &mut hkey,
                &mut disp,
            );
            if st != ERROR_SUCCESS {
                return Err(PlatformError::Io(std::io::Error::from_raw_os_error(
                    st as i32,
                )));
            }
            let st_set = RegSetValueExW(
                hkey,
                ptr::null(),
                0,
                REG_SZ,
                val_w.as_ptr() as *const u8,
                (val_w.len() * 2) as u32,
            );
            RegCloseKey(hkey);
            if st_set != ERROR_SUCCESS {
                return Err(PlatformError::Io(std::io::Error::from_raw_os_error(
                    st_set as i32,
                )));
            }
            Ok(())
        }
    }

    fn clear_default_if_ours(subkey: &str) {
        if query_default_value(subkey).as_deref() == Some(WIN_VERB_NAME) {
            unsafe {
                let subkey_w = to_wide(subkey);
                let mut hkey: HKEY = ptr::null_mut();
                if RegOpenKeyExW(
                    HKEY_CURRENT_USER,
                    subkey_w.as_ptr(),
                    0,
                    KEY_WRITE,
                    &mut hkey,
                ) == ERROR_SUCCESS
                {
                    let _ = RegDeleteValueW(hkey, ptr::null());
                    RegCloseKey(hkey);
                }
            }
        }
        unsafe {
            let verb_key = to_wide(&format!(r"{subkey}\{WIN_VERB_NAME}"));
            let _ = RegDeleteTreeW(HKEY_CURRENT_USER, verb_key.as_ptr());
        }
    }

    pub fn is_default() -> bool {
        query_default_value(DIR_SHELL).as_deref() == Some(WIN_VERB_NAME)
    }

    pub fn set_default(exe_path: &Path) -> Result<(), PlatformError> {
        let exe = strip_long_prefix(&exe_path.to_string_lossy());
        // `%1\.` avoids `\"` escaping when Explorer passes a drive root like `C:\`.
        let cmd = format!("\"{exe}\" \"%1\\.\"");
        for root in [DIR_SHELL, DRIVE_SHELL] {
            set_default_value(root, WIN_VERB_NAME)?;
            set_default_value(&format!(r"{root}\{WIN_VERB_NAME}"), "Open in RustCommander")?;
            set_default_value(&format!(r"{root}\{WIN_VERB_NAME}\command"), &cmd)?;
        }
        Ok(())
    }

    pub fn restore_default() -> Result<(), PlatformError> {
        clear_default_if_ours(DIR_SHELL);
        clear_default_if_ours(DRIVE_SHELL);
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod macos_impl {
    use std::process::Command;

    use super::MACOS_BUNDLE_ID;
    use crate::PlatformError;

    pub fn is_default() -> bool {
        let Ok(out) = Command::new("defaults")
            .args(["read", "-g", "NSFileViewer"])
            .output()
        else {
            return false;
        };
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == MACOS_BUNDLE_ID
    }

    pub fn set_default() -> Result<(), PlatformError> {
        let status = Command::new("defaults")
            .args(["write", "-g", "NSFileViewer", "-string", MACOS_BUNDLE_ID])
            .status()?;
        if !status.success() {
            return Err(PlatformError::Io(std::io::Error::other(
                "defaults write NSFileViewer failed",
            )));
        }
        Ok(())
    }

    pub fn restore_default() -> Result<(), PlatformError> {
        let _ = Command::new("defaults")
            .args(["delete", "-g", "NSFileViewer"])
            .status();
        Ok(())
    }
}

#[cfg(target_os = "linux")]
mod linux_impl {
    use std::fs;
    use std::path::{Path, PathBuf};
    use std::process::Command;

    use super::LINUX_DESKTOP_FILE;
    use crate::PlatformError;

    fn applications_dir() -> Option<PathBuf> {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from) {
            return Some(xdg.join("applications"));
        }
        std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share/applications"))
    }

    fn desktop_path() -> Option<PathBuf> {
        Some(applications_dir()?.join(LINUX_DESKTOP_FILE))
    }

    pub fn is_default() -> bool {
        let Ok(out) = Command::new("xdg-mime")
            .args(["query", "default", "inode/directory"])
            .output()
        else {
            return false;
        };
        out.status.success() && String::from_utf8_lossy(&out.stdout).trim() == LINUX_DESKTOP_FILE
    }

    pub fn set_default(exe_path: &Path) -> Result<(), PlatformError> {
        let apps_dir = applications_dir()
            .ok_or_else(|| PlatformError::Io(std::io::Error::other("HOME not set")))?;
        fs::create_dir_all(&apps_dir)?;
        let path = apps_dir.join(LINUX_DESKTOP_FILE);
        let exe = exe_path.to_string_lossy();
        let desktop_entry = format!(
            "[Desktop Entry]\n\
Type=Application\n\
Name=RustCommander\n\
Comment=Dual-pane file manager\n\
Exec=\"{exe}\" %f\n\
Terminal=false\n\
Categories=System;FileManager;\n\
MimeType=inode/directory;\n"
        );
        fs::write(&path, desktop_entry)?;
        let status = Command::new("xdg-mime")
            .args(["default", LINUX_DESKTOP_FILE, "inode/directory"])
            .status()?;
        if !status.success() {
            return Err(PlatformError::Io(std::io::Error::other(
                "xdg-mime default failed",
            )));
        }
        Ok(())
    }

    pub fn restore_default() -> Result<(), PlatformError> {
        if let Some(path) = desktop_path() {
            let _ = fs::remove_file(path);
        }
        for candidate in [
            "org.gnome.Nautilus.desktop",
            "org.kde.dolphin.desktop",
            "thunar.desktop",
            "nemo.desktop",
            "pcmanfm.desktop",
        ] {
            let exists = Path::new("/usr/share/applications")
                .join(candidate)
                .exists();
            if exists {
                let _ = Command::new("xdg-mime")
                    .args(["default", candidate, "inode/directory"])
                    .status();
                break;
            }
        }
        let _ = Command::new("update-desktop-database")
            .arg(applications_dir().unwrap_or_default())
            .status();
        Ok(())
    }
}
