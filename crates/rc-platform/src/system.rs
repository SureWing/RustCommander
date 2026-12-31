use std::path::{Path, PathBuf};
use std::process::Command;

use crate::PlatformError;

pub fn trash_paths(paths: &[PathBuf]) -> Result<(), PlatformError> {
    if paths.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    let cleaned: Vec<PathBuf> = paths
        .iter()
        .map(|p| {
            let s = p.to_string_lossy();
            let stripped = s
                .strip_prefix(r"\\?\UNC\")
                .map(|r| format!(r"\\{r}"))
                .or_else(|| s.strip_prefix(r"\\?\").map(str::to_string))
                .unwrap_or_else(|| s.into_owned());
            PathBuf::from(stripped)
        })
        .collect();
    #[cfg(not(windows))]
    let cleaned = paths;
    trash::delete_all(cleaned).map_err(|e| PlatformError::Trash(e.to_string()))
}

#[cfg(windows)]
fn shell_open_wide(target: &std::ffi::OsStr) -> Result<(), PlatformError> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let verb: Vec<u16> = std::ffi::OsStr::new("open")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let file: Vec<u16> = target.encode_wide().chain(std::iter::once(0)).collect();
    let res = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if (res as isize) <= 32 {
        return Err(PlatformError::Io(std::io::Error::last_os_error()));
    }
    Ok(())
}

pub fn open_default(path: &Path) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        shell_open_wide(path.as_os_str())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(path).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(path).spawn()?;
        Ok(())
    }
}

pub fn open_url(url: &str) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        shell_open_wide(std::ffi::OsStr::new(url))
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(url).spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        Command::new("xdg-open").arg(url).spawn()?;
        Ok(())
    }
}

fn format_secs_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let day_secs = secs.rem_euclid(86_400);
    let hour = day_secs / 3600;
    let min = (day_secs % 3600) / 60;

    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    if m <= 2 {
        y += 1;
    }
    format!("{y:04}-{m:02}-{d:02} {hour:02}:{min:02}")
}

/// Format a `SystemTime` as `YYYY-MM-DD HH:MM` in the OS local timezone.
pub fn format_system_time_local(time: Option<std::time::SystemTime>) -> String {
    let Some(t) = time else {
        return "-".to_string();
    };
    let secs: i64 = match t.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => match i64::try_from(d.as_secs()) {
            Ok(s) => s,
            Err(_) => return "-".to_string(),
        },
        Err(e) => match i64::try_from(e.duration().as_secs()) {
            Ok(s) => -s,
            Err(_) => return "-".to_string(),
        },
    };

    #[cfg(unix)]
    #[allow(irrefutable_let_patterns)]
    {
        if let Ok(t_val) = libc::time_t::try_from(secs) {
            let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
            let ptr = unsafe { libc::localtime_r(&t_val, tm.as_mut_ptr()) };
            if !ptr.is_null() {
                let tm = unsafe { tm.assume_init() };
                return format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    tm.tm_year + 1900,
                    tm.tm_mon + 1,
                    tm.tm_mday,
                    tm.tm_hour,
                    tm.tm_min
                );
            }
        }
    }

    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
        use windows_sys::Win32::System::Time::{
            FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime,
        };
        if let Some(ticks) = secs
            .checked_add(11_644_473_600)
            .and_then(|s| s.checked_mul(10_000_000))
        {
            if ticks >= 0 {
                let u = ticks as u64;
                let utc_ft = FILETIME {
                    dwLowDateTime: (u & 0xFFFF_FFFF) as u32,
                    dwHighDateTime: (u >> 32) as u32,
                };
                let mut utc_st: SYSTEMTIME = unsafe { std::mem::zeroed() };
                let mut local_st: SYSTEMTIME = unsafe { std::mem::zeroed() };
                unsafe {
                    if FileTimeToSystemTime(&utc_ft, &mut utc_st) != 0
                        && SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc_st, &mut local_st)
                            != 0
                    {
                        return format!(
                            "{:04}-{:02}-{:02} {:02}:{:02}",
                            local_st.wYear,
                            local_st.wMonth,
                            local_st.wDay,
                            local_st.wHour,
                            local_st.wMinute
                        );
                    }
                }
            }
        }
    }

    format_secs_utc(secs)
}

pub fn open_terminal_at(dir: &Path, custom_terminal: Option<&str>) -> Result<(), PlatformError> {
    if let Some(cmd) = custom_terminal.filter(|s| !s.trim().is_empty()) {
        Command::new(cmd).current_dir(dir).spawn()?;
        return Ok(());
    }
    #[cfg(windows)]
    {
        let dir_str = dir.to_string_lossy();
        // `wt.exe` splits arguments on unescaped `;` and breaks on trailing `\` inside quotes.
        if !dir_str.contains(';') && !dir_str.ends_with('\\') {
            if Command::new("wt.exe")
                .args(["-d", dir_str.as_ref()])
                .spawn()
                .is_ok()
            {
                return Ok(());
            }
        }
        Command::new("powershell.exe").current_dir(dir).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-a", "Terminal", "--", &dir.to_string_lossy()])
            .spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        for term in [
            "x-terminal-emulator",
            "gnome-terminal",
            "konsole",
            "xfce4-terminal",
            "xterm",
        ] {
            if Command::new(term).current_dir(dir).spawn().is_ok() {
                return Ok(());
            }
        }
        Err(PlatformError::Unsupported("no terminal emulator found"))
    }
}

pub fn reveal_in_system_explorer(path: &Path) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let raw = path.to_string_lossy();
        let clean = raw
            .strip_prefix(r"\\?\UNC\")
            .map(|r| format!(r"\\{r}"))
            .or_else(|| raw.strip_prefix(r"\\?\").map(str::to_string))
            .unwrap_or_else(|| raw.into_owned());
        let raw_arg = format!("/select,\"{clean}\"");
        Command::new("explorer.exe").raw_arg(raw_arg).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .args(["-R", &path.to_string_lossy()])
            .spawn()?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        };
        Command::new("xdg-open").arg(target).spawn()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_system_time_local_formats_correctly() {
        assert_eq!(format_system_time_local(None), "-");
        let formatted = format_system_time_local(Some(std::time::SystemTime::now()));
        let bytes = formatted.as_bytes();
        assert_eq!(bytes.len(), 16, "unexpected format: {formatted}");
        assert_eq!(bytes[4], b'-');
        assert_eq!(bytes[7], b'-');
        assert_eq!(bytes[10], b' ');
        assert_eq!(bytes[13], b':');
    }
}
