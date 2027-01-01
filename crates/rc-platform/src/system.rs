use std::path::{Path, PathBuf};
use std::process::Command;

use crate::PlatformError;

#[cfg(unix)]
fn spawn_and_reap(mut cmd: Command) -> std::io::Result<()> {
    use std::process::Stdio;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    let _ = std::thread::Builder::new()
        .name("rc-reap".to_string())
        .spawn(move || {
            let _ = child.wait();
        });
    Ok(())
}

#[cfg(not(unix))]
#[allow(dead_code)]
fn spawn_and_reap(mut cmd: Command) -> std::io::Result<()> {
    cmd.spawn()?;
    Ok(())
}

/// Map a `ShellExecuteW` return value (`<= 32`) directly to a readable error.
/// `ShellExecuteW` does NOT set `GetLastError()` on failure.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub(crate) fn shell_execute_error(code: isize) -> PlatformError {
    let msg = match code {
        0 => "out of memory or resources",
        2 => "file not found",
        3 => "path not found",
        5 => "access denied",
        8 => "not enough memory to complete operation",
        11 => "invalid or corrupt executable format",
        26 => "sharing violation",
        27 => "file name association is incomplete or invalid",
        28 => "DDE transaction timed out",
        29 => "DDE transaction failed",
        30 => "DDE transaction could not complete because other transactions are busy",
        31 => "no application is associated with the given file name extension",
        32 => "specified DLL was not found",
        other => {
            return PlatformError::Io(std::io::Error::other(format!(
                "ShellExecuteW failed with code {other}"
            )));
        }
    };
    PlatformError::Io(std::io::Error::other(format!(
        "ShellExecuteW failed ({code}): {msg}"
    )))
}

#[cfg_attr(not(any(unix, test)), allow(dead_code))]
fn is_allowed_url_scheme(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.bytes().any(|b| b.is_ascii_control()) {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("mailto:")
}

/// Split a custom terminal command string respecting simple single/double quotes.
fn split_command_line(raw: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        match quote {
            Some(q) if ch == q => {
                quote = None;
            }
            Some(_) => {
                if ch == '\\' && quote == Some('"') {
                    if let Some(&next) = chars.peek() {
                        if next == '"' || next == '\\' {
                            current.push(chars.next().unwrap());
                            continue;
                        }
                    }
                }
                current.push(ch);
            }
            None if ch == '"' || ch == '\'' => {
                quote = Some(ch);
            }
            None if ch.is_whitespace() => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
            }
            None => current.push(ch),
        }
    }
    if !current.is_empty() {
        parts.push(current);
    }
    parts
}

#[cfg_attr(not(any(all(unix, not(target_os = "macos")), test)), allow(dead_code))]
fn linux_reveal_target(path: &Path) -> &Path {
    if path.is_dir() {
        path
    } else {
        path.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."))
    }
}

pub fn trash_paths(paths: &[PathBuf]) -> Result<(), PlatformError> {
    if paths.is_empty() {
        return Ok(());
    }
    #[cfg(windows)]
    let cleaned: Vec<PathBuf> = paths
        .iter()
        .map(|p| PathBuf::from(crate::strip_extended_path_prefix(&p.to_string_lossy())))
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
    let code = res as isize;
    if code <= 32 {
        return Err(shell_execute_error(code));
    }
    Ok(())
}

pub fn open_default(path: &Path) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        let clean = crate::strip_extended_path_prefix(&path.to_string_lossy());
        shell_open_wide(std::ffi::OsStr::new(&clean))
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.arg("--").arg(path);
        spawn_and_reap(cmd)?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new("xdg-open");
        cmd.arg("--").arg(path);
        spawn_and_reap(cmd)?;
        Ok(())
    }
}

pub fn open_url(url: &str) -> Result<(), PlatformError> {
    if !is_allowed_url_scheme(url) {
        return Err(PlatformError::Io(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "unsupported URL scheme (allowed: http, https, mailto)",
        )));
    }
    #[cfg(windows)]
    {
        shell_open_wide(std::ffi::OsStr::new(url.trim()))
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.arg("--").arg(url.trim());
        spawn_and_reap(cmd)?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let mut cmd = Command::new("xdg-open");
        cmd.arg("--").arg(url.trim());
        spawn_and_reap(cmd)?;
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
    let work_dir: PathBuf = {
        #[cfg(windows)]
        {
            PathBuf::from(crate::strip_extended_path_prefix(&dir.to_string_lossy()))
        }
        #[cfg(not(windows))]
        {
            dir.to_path_buf()
        }
    };
    if let Some(raw_cmd) = custom_terminal.filter(|s| !s.trim().is_empty()) {
        let parts = split_command_line(raw_cmd.trim());
        if let Some((prog, args)) = parts.split_first() {
            let mut cmd = Command::new(prog);
            cmd.args(args).current_dir(&work_dir);
            spawn_and_reap(cmd)?;
            return Ok(());
        }
    }
    #[cfg(windows)]
    {
        let dir_str = work_dir.to_string_lossy();
        // `wt.exe` interprets `;` as a subcommand separator and breaks on trailing `\` inside quotes.
        if !dir_str.contains(';')
            && !dir_str.contains('"')
            && !dir_str.ends_with('\\')
            && Command::new("wt.exe")
                .args(["-d", dir_str.as_ref()])
                .spawn()
                .is_ok()
        {
            return Ok(());
        }
        if Command::new("powershell.exe")
            .arg("-NoExit")
            .current_dir(&work_dir)
            .spawn()
            .is_ok()
        {
            return Ok(());
        }
        Command::new("cmd.exe").current_dir(&work_dir).spawn()?;
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.args(["-a", "Terminal", "--"]).arg(work_dir.as_os_str());
        spawn_and_reap(cmd)?;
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
            let mut cmd = Command::new(term);
            cmd.current_dir(&work_dir);
            if spawn_and_reap(cmd).is_ok() {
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
        let clean = crate::strip_extended_path_prefix(&path.to_string_lossy());
        let is_drive_root = clean.len() == 3
            && clean.as_bytes()[0].is_ascii_alphabetic()
            && clean.as_bytes()[1] == b':'
            && clean.as_bytes()[2] == b'\\';
        if is_drive_root || clean.ends_with('\\') {
            // Avoid `/select,"C:\"` where `\"` escapes the closing quote.
            Command::new("explorer.exe").arg(&clean).spawn()?;
        } else {
            let raw_arg = format!("/select,\"{clean}\"");
            Command::new("explorer.exe").raw_arg(raw_arg).spawn()?;
        }
        Ok(())
    }
    #[cfg(target_os = "macos")]
    {
        let mut cmd = Command::new("open");
        cmd.args(["-R", "--"]).arg(path.as_os_str());
        spawn_and_reap(cmd)?;
        Ok(())
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let target = linux_reveal_target(path);
        let mut cmd = Command::new("xdg-open");
        cmd.arg("--").arg(target);
        spawn_and_reap(cmd)?;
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

    #[test]
    fn shell_execute_error_maps_known_codes() {
        assert!(shell_execute_error(2)
            .to_string()
            .contains("file not found"));
        assert!(shell_execute_error(5).to_string().contains("access denied"));
        assert!(shell_execute_error(31)
            .to_string()
            .contains("no application"));
        assert!(shell_execute_error(19).to_string().contains("19"));
    }

    #[test]
    fn url_scheme_allowlist_filters_dangerous_schemes() {
        assert!(is_allowed_url_scheme("https://example.com"));
        assert!(is_allowed_url_scheme("HTTP://example.com/a"));
        assert!(is_allowed_url_scheme("mailto:user@example.com"));
        assert!(!is_allowed_url_scheme("file:///etc/passwd"));
        assert!(!is_allowed_url_scheme("javascript:alert(1)"));
        assert!(!is_allowed_url_scheme(""));
        assert!(!is_allowed_url_scheme("https://example.com/\nfoo"));
    }

    #[test]
    fn split_command_line_handles_quotes_and_args() {
        assert_eq!(
            split_command_line(r#""/opt/my term/term" --flag 'a b'"#),
            vec!["/opt/my term/term", "--flag", "a b"]
        );
        assert_eq!(
            split_command_line("alacritty -e zsh"),
            vec!["alacritty", "-e", "zsh"]
        );
    }

    #[test]
    fn linux_reveal_target_handles_bare_relative_filename() {
        assert_eq!(linux_reveal_target(Path::new("foo.txt")), Path::new("."));
        assert_eq!(
            linux_reveal_target(Path::new("/tmp/foo.txt")),
            Path::new("/tmp")
        );
    }
}
