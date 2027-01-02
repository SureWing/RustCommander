use std::path::PathBuf;

use crate::PlatformError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClipboardOp {
    Copy,
    Cut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClipboardFiles {
    pub op: ClipboardOp,
    pub paths: Vec<PathBuf>,
}

pub fn write_file_clipboard(files: &ClipboardFiles) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        write_clipboard_windows(files)
    }
    #[cfg(target_os = "linux")]
    {
        write_clipboard_linux(files)
    }
    #[cfg(target_os = "macos")]
    {
        write_clipboard_macos(files)
    }
}

pub fn read_file_clipboard() -> Result<Option<ClipboardFiles>, PlatformError> {
    #[cfg(windows)]
    {
        read_clipboard_windows()
    }
    #[cfg(target_os = "linux")]
    {
        read_clipboard_linux()
    }
    #[cfg(target_os = "macos")]
    {
        read_clipboard_macos()
    }
}

#[cfg(windows)]
fn write_clipboard_windows(files: &ClipboardFiles) -> Result<(), PlatformError> {
    use std::ffi::OsStr;
    use std::mem::size_of;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GHND};
    use windows_sys::Win32::UI::Shell::DROPFILES;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE,
    };

    const CF_HDROP: u32 = 15;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_MOVE: u32 = 2;

    if files.paths.is_empty() {
        return Ok(());
    }

    let mut wide_list: Vec<u16> = Vec::new();
    for p in &files.paths {
        let clean = crate::strip_extended_path_prefix(&p.to_string_lossy());
        if clean.contains('\0') {
            continue;
        }
        wide_list.extend(clean.encode_utf16());
        wide_list.push(0);
    }
    if wide_list.is_empty() {
        return Ok(());
    }
    wide_list.push(0); // double null terminator

    let byte_len = wide_list
        .len()
        .checked_mul(size_of::<u16>())
        .and_then(|n| n.checked_add(size_of::<DROPFILES>()))
        .ok_or_else(|| PlatformError::Clipboard("clipboard payload too large".into()))?;

    unsafe {
        // EmptyClipboard requires a non-NULL owner HWND to reliably claim ownership.
        let static_cls: Vec<u16> = OsStr::new("STATIC")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let owner = CreateWindowExW(
            0,
            static_cls.as_ptr(),
            ptr::null(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE,
            ptr::null_mut(),
            GetModuleHandleW(ptr::null()),
            ptr::null(),
        );
        struct OwnerGuard(windows_sys::Win32::Foundation::HWND);
        impl Drop for OwnerGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe {
                        DestroyWindow(self.0);
                    }
                }
            }
        }
        let _owner_guard = OwnerGuard(owner);

        if OpenClipboard(owner) == 0 {
            return Err(PlatformError::Clipboard("OpenClipboard failed".into()));
        }
        struct ClipboardGuard;
        impl Drop for ClipboardGuard {
            fn drop(&mut self) {
                unsafe {
                    CloseClipboard();
                }
            }
        }
        let _clip_guard = ClipboardGuard;

        if EmptyClipboard() == 0 {
            return Err(PlatformError::Clipboard("EmptyClipboard failed".into()));
        }

        let hmem = GlobalAlloc(GHND, byte_len);
        if hmem.is_null() {
            return Err(PlatformError::Clipboard("GlobalAlloc failed".into()));
        }
        let locked = GlobalLock(hmem) as *mut u8;
        if locked.is_null() {
            let _ = windows_sys::Win32::Foundation::GlobalFree(hmem);
            return Err(PlatformError::Clipboard("GlobalLock failed".into()));
        }
        let header = DROPFILES {
            pFiles: size_of::<DROPFILES>() as u32,
            pt: windows_sys::Win32::Foundation::POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: 1,
        };
        ptr::write(locked as *mut DROPFILES, header);
        let dst_chars = locked.add(size_of::<DROPFILES>()) as *mut u16;
        ptr::copy_nonoverlapping(wide_list.as_ptr(), dst_chars, wide_list.len());
        GlobalUnlock(hmem);
        if SetClipboardData(CF_HDROP, hmem).is_null() {
            let _ = windows_sys::Win32::Foundation::GlobalFree(hmem);
            return Err(PlatformError::Clipboard("SetClipboardData failed".into()));
        }

        let fmt_name: Vec<u16> = OsStr::new("Preferred DropEffect")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let drop_fmt = RegisterClipboardFormatW(fmt_name.as_ptr());
        let mut wrote_effect = false;
        if drop_fmt != 0 {
            let eff_mem = GlobalAlloc(GHND, size_of::<u32>());
            if !eff_mem.is_null() {
                let eff_ptr = GlobalLock(eff_mem) as *mut u32;
                if !eff_ptr.is_null() {
                    *eff_ptr = match files.op {
                        ClipboardOp::Copy => DROPEFFECT_COPY,
                        ClipboardOp::Cut => DROPEFFECT_MOVE,
                    };
                    GlobalUnlock(eff_mem);
                    if !SetClipboardData(drop_fmt, eff_mem).is_null() {
                        wrote_effect = true;
                    } else {
                        let _ = windows_sys::Win32::Foundation::GlobalFree(eff_mem);
                    }
                } else {
                    let _ = windows_sys::Win32::Foundation::GlobalFree(eff_mem);
                }
            }
        }
        if files.op == ClipboardOp::Cut && !wrote_effect {
            // Roll back CF_HDROP so a failed Cut never leaves clipboard looking like a Copy.
            let _ = EmptyClipboard();
            return Err(PlatformError::Clipboard(
                "failed to set Preferred DropEffect for cut operation".into(),
            ));
        }
    }
    Ok(())
}

#[cfg(windows)]
fn read_clipboard_windows() -> Result<Option<ClipboardFiles>, PlatformError> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::ptr;
    use windows_sys::Win32::System::DataExchange::{
        CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        RegisterClipboardFormatW,
    };
    use windows_sys::Win32::System::Memory::{GlobalLock, GlobalSize, GlobalUnlock};
    use windows_sys::Win32::UI::Shell::DragQueryFileW;

    const CF_HDROP: u32 = 15;
    const DROPEFFECT_COPY: u32 = 1;
    const DROPEFFECT_MOVE: u32 = 2;
    const MAX_FILES: u32 = 100_000;
    const MAX_PATH_CHARS: u32 = 32_768;

    unsafe {
        if IsClipboardFormatAvailable(CF_HDROP) == 0 {
            return Ok(None);
        }
        if OpenClipboard(ptr::null_mut()) == 0 {
            return Err(PlatformError::Clipboard("OpenClipboard failed".into()));
        }
        struct ClipboardGuard;
        impl Drop for ClipboardGuard {
            fn drop(&mut self) {
                unsafe {
                    CloseClipboard();
                }
            }
        }
        let _clip_guard = ClipboardGuard;

        let hdrop = GetClipboardData(CF_HDROP);
        if hdrop.is_null() {
            return Ok(None);
        }
        let count = DragQueryFileW(hdrop as _, u32::MAX, ptr::null_mut(), 0).min(MAX_FILES);
        let mut paths = Vec::with_capacity((count as usize).min(1024));
        for i in 0..count {
            let len = DragQueryFileW(hdrop as _, i, ptr::null_mut(), 0);
            if len == 0 || len > MAX_PATH_CHARS {
                continue;
            }
            let Some(buf_len) = (len as usize).checked_add(1) else {
                continue;
            };
            let mut buf = vec![0u16; buf_len];
            let written = DragQueryFileW(hdrop as _, i, buf.as_mut_ptr(), len + 1);
            if written == 0 {
                continue;
            }
            paths.push(PathBuf::from(std::ffi::OsString::from_wide(
                &buf[..(written as usize).min(len as usize)],
            )));
        }

        let mut op = ClipboardOp::Copy;
        let fmt_name: Vec<u16> = OsStr::new("Preferred DropEffect")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let drop_fmt = RegisterClipboardFormatW(fmt_name.as_ptr());
        if drop_fmt != 0 && IsClipboardFormatAvailable(drop_fmt) != 0 {
            let eff = GetClipboardData(drop_fmt);
            if !eff.is_null() && GlobalSize(eff) >= std::mem::size_of::<u32>() {
                let p = GlobalLock(eff) as *const u32;
                if !p.is_null() {
                    let flags = *p;
                    if (flags & DROPEFFECT_MOVE) != 0 && (flags & DROPEFFECT_COPY) == 0 {
                        op = ClipboardOp::Cut;
                    }
                    GlobalUnlock(eff);
                }
            }
        }
        if paths.is_empty() {
            Ok(None)
        } else {
            Ok(Some(ClipboardFiles { op, paths }))
        }
    }
}

#[cfg(target_os = "linux")]
fn write_clipboard_linux(files: &ClipboardFiles) -> Result<(), PlatformError> {
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::process::{Command, Stdio};

    if files.paths.is_empty() {
        return Ok(());
    }

    let mode = match files.op {
        ClipboardOp::Copy => b"copy".as_slice(),
        ClipboardOp::Cut => b"cut".as_slice(),
    };
    let mut payload = Vec::from(mode);
    for p in &files.paths {
        payload.extend_from_slice(b"\nfile://");
        payload.extend_from_slice(encode_file_uri_bytes(p.as_os_str().as_bytes()).as_bytes());
    }
    let try_cmd = |cmd: &str, args: &[&str]| -> bool {
        if let Ok(mut child) = Command::new(cmd)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                if stdin.write_all(&payload).is_err() {
                    let _ = child.wait();
                    return false;
                }
            }
            // Wait briefly for helpers that exit or fork a clipboard owner daemon (wl-copy/xclip).
            // Spawn a waiter thread if still running after writing wouldn't report exit status,
            // so wait directly (both wl-copy and xclip daemonize immediately on EOF).
            return child.wait().is_ok_and(|s| s.success());
        }
        false
    };
    if try_cmd("wl-copy", &["--type", "x-special/gnome-copied-files"])
        || try_cmd(
            "xclip",
            &[
                "-selection",
                "clipboard",
                "-t",
                "x-special/gnome-copied-files",
            ],
        )
    {
        Ok(())
    } else {
        Err(PlatformError::Clipboard(
            "neither wl-copy nor xclip available".into(),
        ))
    }
}

#[cfg(target_os = "linux")]
fn read_clipboard_linux() -> Result<Option<ClipboardFiles>, PlatformError> {
    use std::process::Command;

    let read_mime = |mime: &str| -> Option<Vec<u8>> {
        let wl = Command::new("wl-paste").args(["--type", mime]).output();
        match wl {
            Ok(out) if out.status.success() => return Some(out.stdout),
            _ => {}
        }
        Command::new("xclip")
            .args(["-selection", "clipboard", "-o", "-t", mime])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| o.stdout)
    };

    if let Some(parsed) =
        read_mime("x-special/gnome-copied-files").and_then(|b| parse_gnome_copied_files(&b))
    {
        return Ok(Some(parsed));
    }
    if let Some(parsed) = read_mime("text/uri-list").and_then(|b| parse_uri_list(&b)) {
        return Ok(Some(parsed));
    }
    Ok(None)
}

#[cfg(target_os = "macos")]
fn macos_clipboard_state() -> &'static std::sync::Mutex<Option<(ClipboardOp, Vec<PathBuf>, i64)>> {
    static STATE: std::sync::OnceLock<std::sync::Mutex<Option<(ClipboardOp, Vec<PathBuf>, i64)>>> =
        std::sync::OnceLock::new();
    STATE.get_or_init(|| std::sync::Mutex::new(None))
}

#[cfg(target_os = "macos")]
fn write_clipboard_macos(files: &ClipboardFiles) -> Result<(), PlatformError> {
    use std::process::Command;

    if files.paths.is_empty() {
        return Ok(());
    }
    let script = r#"ObjC.import("AppKit");
function run(argv) {
  var pb = $.NSPasteboard.generalPasteboard;
  pb.clearContents;
  var arr = $.NSMutableArray.array;
  for (var i = 0; i < argv.length; i++) {
    arr.addObject($.NSURL.fileURLWithPath($(argv[i])));
  }
  if (!pb.writeObjects(arr)) {
    throw new Error("NSPasteboard writeObjects failed");
  }
  return String(pb.changeCount);
}"#;
    let mut cmd = Command::new("osascript");
    cmd.args(["-l", "JavaScript", "-e", script, "--"]);
    for p in &files.paths {
        cmd.arg(p.as_os_str());
    }
    let output = cmd
        .output()
        .map_err(|e| PlatformError::Clipboard(format!("failed to invoke osascript: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(PlatformError::Clipboard(format!(
            "osascript clipboard write failed: {}",
            stderr.trim()
        )));
    }
    let change_count = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<i64>()
        .unwrap_or(0);
    if let Ok(mut guard) = macos_clipboard_state().lock() {
        *guard = Some((files.op, files.paths.clone(), change_count));
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn read_clipboard_macos() -> Result<Option<ClipboardFiles>, PlatformError> {
    use std::process::Command;

    let script = r#"ObjC.import("AppKit");
function run() {
  var pb = $.NSPasteboard.generalPasteboard;
  var paths = [];
  var opts = $({NSPasteboardURLReadingFileURLsOnlyKey: true});
  var objs = pb.readObjectsForClassesOptions($([$.NSURL]), opts);
  if (objs) {
    var count = objs.count;
    for (var i = 0; i < count; i++) {
      var u = objs.objectAtIndex(i);
      if (u && u.isFileURL) {
        paths.push(ObjC.unwrap(u.path));
      }
    }
  }
  return JSON.stringify({ changeCount: Number(pb.changeCount), paths: paths });
}"#;
    let output = Command::new("osascript")
        .args(["-l", "JavaScript", "-e", script])
        .output()
        .ok()
        .filter(|o| o.status.success());
    let Some(output) = output else {
        return Ok(None);
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let (change_count, paths) = parse_macos_clipboard_json(text.trim_end_matches(['\r', '\n']));
    if paths.is_empty() {
        // Pasteboard no longer holds file URLs (e.g. text was copied after a cut): clear stale state.
        if let Ok(mut guard) = macos_clipboard_state().lock() {
            *guard = None;
        }
        return Ok(None);
    }
    let mut op = ClipboardOp::Copy;
    if let Ok(guard) = macos_clipboard_state().lock() {
        if let Some((stored_op, _, stored_cc)) = guard.as_ref() {
            if *stored_cc != 0 && *stored_cc == change_count && *stored_op == ClipboardOp::Cut {
                op = ClipboardOp::Cut;
            }
        }
    }
    Ok(Some(ClipboardFiles { op, paths }))
}

#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn parse_macos_clipboard_json(raw: &str) -> (i64, Vec<PathBuf>) {
    // Lightweight parser matching `{"changeCount":123,"paths":["..."]}` without pulling serde_json.
    let mut change_count = -1i64;
    if let Some(idx) = raw.find("\"changeCount\":") {
        let rest = raw[idx + "\"changeCount\":".len()..].trim_start();
        let num_end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '-'))
            .unwrap_or(rest.len());
        if let Ok(n) = rest[..num_end].parse::<i64>() {
            change_count = n;
        }
    }
    let mut paths = Vec::new();
    let Some(p_idx) = raw.find("\"paths\":") else {
        return (change_count, paths);
    };
    let rest = raw[p_idx + "\"paths\":".len()..].trim_start();
    let Some(arr) = rest.strip_prefix('[') else {
        return (change_count, paths);
    };
    let mut chars = arr.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            ']' => break,
            '"' => {
                let mut s = String::new();
                while let Some(sc) = chars.next() {
                    if sc == '"' {
                        break;
                    }
                    if sc == '\\' {
                        match chars.next() {
                            Some('"') => s.push('"'),
                            Some('\\') => s.push('\\'),
                            Some('/') => s.push('/'),
                            Some('b') => s.push('\u{0008}'),
                            Some('f') => s.push('\u{000C}'),
                            Some('n') => s.push('\n'),
                            Some('r') => s.push('\r'),
                            Some('t') => s.push('\t'),
                            Some('u') => {
                                let hex: String = (0..4).filter_map(|_| chars.next()).collect();
                                if let Ok(code) = u16::from_str_radix(&hex, 16) {
                                    if (0xD800..=0xDBFF).contains(&code) {
                                        // High surrogate: consume paired `\uXXXX` low surrogate so
                                        // emoji and supplementary CJK characters in filenames survive.
                                        let mut low_code = None;
                                        if chars.peek() == Some(&'\\') {
                                            let mut look = chars.clone();
                                            let _ = look.next(); // '\\'
                                            if look.next() == Some('u') {
                                                let lhex: String =
                                                    (0..4).filter_map(|_| look.next()).collect();
                                                if let Ok(low) = u16::from_str_radix(&lhex, 16) {
                                                    if (0xDC00..=0xDFFF).contains(&low) {
                                                        low_code = Some(low);
                                                        chars = look;
                                                    }
                                                }
                                            }
                                        }
                                        if let Some(low) = low_code {
                                            let hi = (code - 0xD800) as u32;
                                            let lo = (low - 0xDC00) as u32;
                                            let cp = 0x10000 + ((hi << 10) | lo);
                                            if let Some(c) = char::from_u32(cp) {
                                                s.push(c);
                                            }
                                        }
                                    } else if let Some(c) = char::from_u32(code as u32) {
                                        s.push(c);
                                    }
                                }
                            }
                            Some(other) => s.push(other),
                            None => break,
                        }
                    } else {
                        s.push(sc);
                    }
                }
                if !s.is_empty() {
                    paths.push(PathBuf::from(s));
                }
            }
            _ => {}
        }
    }
    (change_count, paths)
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn encode_file_uri_bytes(path: &[u8]) -> String {
    let mut out = String::with_capacity(path.len());
    for &b in path {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn decode_file_uri_bytes(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'%' && i + 2 < raw.len() {
            if let Ok(hex) = std::str::from_utf8(&raw[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(raw[i]);
        i += 1;
    }
    out
}

/// Strictly parse a local `file://` URI into decoded path bytes.
/// Accepts only `file:///...` or case-insensitive `file://localhost/...`;
/// rejects empty paths and remote authorities.
#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_local_file_uri(line: &[u8]) -> Option<Vec<u8>> {
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    if line.len() < 8 {
        return None;
    }
    if !line[..7].eq_ignore_ascii_case(b"file://") {
        return None;
    }
    let rest = &line[7..];
    let path_part = if rest.starts_with(b"/") {
        rest
    } else if rest.len() >= 10 && rest[..9].eq_ignore_ascii_case(b"localhost") && rest[9] == b'/' {
        &rest[9..]
    } else {
        return None;
    };
    if path_part.is_empty() {
        return None;
    }
    let decoded = decode_file_uri_bytes(path_part);
    if decoded.is_empty() || decoded.contains(&0) {
        return None;
    }
    Some(decoded)
}

#[cfg(unix)]
fn bytes_to_pathbuf(bytes: Vec<u8>) -> PathBuf {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(OsString::from_vec(bytes))
}

#[cfg(not(unix))]
#[cfg_attr(not(test), allow(dead_code))]
fn bytes_to_pathbuf(bytes: Vec<u8>) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_gnome_copied_files(bytes: &[u8]) -> Option<ClipboardFiles> {
    let mut lines = bytes.split(|&b| b == b'\n');
    let first = lines.next()?;
    let first = first.strip_suffix(b"\r").unwrap_or(first);
    let op = match first {
        b"cut" => ClipboardOp::Cut,
        b"copy" => ClipboardOp::Copy,
        _ => return None,
    };
    let paths: Vec<PathBuf> = lines
        .filter_map(parse_local_file_uri)
        .map(bytes_to_pathbuf)
        .collect();
    if paths.is_empty() {
        None
    } else {
        Some(ClipboardFiles { op, paths })
    }
}

#[cfg_attr(not(any(target_os = "linux", test)), allow(dead_code))]
fn parse_uri_list(bytes: &[u8]) -> Option<ClipboardFiles> {
    let paths: Vec<PathBuf> = bytes
        .split(|&b| b == b'\n')
        .filter(|l| !l.is_empty() && !l.starts_with(b"#"))
        .filter_map(parse_local_file_uri)
        .map(bytes_to_pathbuf)
        .collect();
    if paths.is_empty() {
        None
    } else {
        Some(ClipboardFiles {
            op: ClipboardOp::Copy,
            paths,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uri_encode_decode_roundtrip() {
        let p = "/home/user/我的 文档/a #1 100%.txt";
        let enc = encode_file_uri_bytes(p.as_bytes());
        assert!(!enc.contains(' '));
        assert!(!enc.contains('#'));
        assert_eq!(decode_file_uri_bytes(enc.as_bytes()), p.as_bytes());
    }

    #[test]
    fn parse_local_file_uri_validates_authority_and_empty_path() {
        assert_eq!(
            parse_local_file_uri(b"file:///tmp/a%20b.txt"),
            Some(b"/tmp/a b.txt".to_vec())
        );
        assert_eq!(
            parse_local_file_uri(b"FILE://LocalHost/tmp/x.txt\r"),
            Some(b"/tmp/x.txt".to_vec())
        );
        assert_eq!(parse_local_file_uri(b"file://remotehost/tmp/x.txt"), None);
        assert_eq!(parse_local_file_uri(b"file://"), None);
        assert_eq!(parse_local_file_uri(b"file://localhost"), None);
        assert_eq!(parse_local_file_uri(b"file:///bad%00path"), None);
    }

    #[test]
    fn parse_gnome_and_uri_list_payloads() {
        let gnome = b"cut\nfile:///tmp/one.txt\nfile://remotehost/skip\nfile://localhost/tmp/two\n";
        let parsed = parse_gnome_copied_files(gnome).unwrap();
        assert_eq!(parsed.op, ClipboardOp::Cut);
        assert_eq!(
            parsed.paths,
            vec![PathBuf::from("/tmp/one.txt"), PathBuf::from("/tmp/two")]
        );

        let uris = b"# comment\r\nfile:///tmp/a\r\nfile:///tmp/b%20c\r\n";
        let parsed_uri = parse_uri_list(uris).unwrap();
        assert_eq!(parsed_uri.op, ClipboardOp::Copy);
        assert_eq!(
            parsed_uri.paths,
            vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b c")]
        );
    }

    #[test]
    #[cfg(unix)]
    fn parse_gnome_preserves_non_utf8_bytes_on_unix() {
        use std::os::unix::ffi::OsStrExt;
        let payload = b"copy\nfile:///tmp/\xFF\xFE.bin\n";
        let parsed = parse_gnome_copied_files(payload).unwrap();
        assert_eq!(parsed.paths[0].as_os_str().as_bytes(), b"/tmp/\xFF\xFE.bin");
    }

    #[test]
    fn parse_macos_clipboard_json_preserves_whitespace_and_escapes() {
        let raw = r#"{"changeCount":42,"paths":[" /tmp/ lead and trail ","/tmp/a\"b\\c\nd","/tmp/\uD83D\uDCC1 folder/\uD83D\uDE00.txt"]}"#;
        let (cc, paths) = parse_macos_clipboard_json(raw);
        assert_eq!(cc, 42);
        assert_eq!(
            paths,
            vec![
                PathBuf::from(" /tmp/ lead and trail "),
                PathBuf::from("/tmp/a\"b\\c\nd"),
                PathBuf::from("/tmp/📁 folder/😀.txt"),
            ]
        );
    }

    #[test]
    fn write_empty_clipboard_is_noop_ok() {
        let files = ClipboardFiles {
            op: ClipboardOp::Copy,
            paths: Vec::new(),
        };
        assert!(write_file_clipboard(&files).is_ok());
    }
}
