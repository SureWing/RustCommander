use std::path::{Path, PathBuf};

/// A single lightweight path match returned by an OS/third-party file index engine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexedHit {
    pub path: PathBuf,
    pub is_dir: bool,
}

/// Instant index backend powering cross-directory search.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexBackend {
    Everything,
    Spotlight,
    Plocate,
}

/// Options for querying a running Everything instance over Win32 `WM_COPYDATA`.
#[derive(Debug, Clone, Copy)]
pub struct EverythingQueryOptions<'a> {
    pub scope_dir: Option<&'a Path>,
    pub case_sensitive: bool,
    pub use_regex: bool,
    pub max_results: usize,
    pub instance: Option<&'a str>,
}

pub const EVERYTHING_IPC_COPYDATAQUERYW: usize = 2;
pub const EVERYTHING_IPC_COPYDATA_QUERY2W: usize = 18;
pub const EVERYTHING_IPC_MATCHCASE: u32 = 0x0000_0001;
pub const EVERYTHING_IPC_REGEX: u32 = 0x0000_0008;
pub const EVERYTHING_IPC_FOLDER: u32 = 0x0000_0001;
pub const EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME: u32 = 0x0000_0004;
pub const EVERYTHING_IPC_SORT_NAME_ASCENDING: u32 = 1;

/// Build an Everything search expression scoped to `scope_dir` if provided.
pub fn build_everything_query_string(query: &str, scope_dir: Option<&Path>) -> String {
    build_everything_query_string_ex(query, scope_dir, false)
}

/// Build an Everything search expression scoped to `scope_dir`, keeping `OR` precedence
/// and regex matching safely constrained within `scope_dir`.
pub fn build_everything_query_string_ex(
    query: &str,
    scope_dir: Option<&Path>,
    use_regex: bool,
) -> String {
    let trimmed = query.trim();
    match scope_dir {
        Some(dir) => {
            let clean = crate::strip_extended_path_prefix(&dir.to_string_lossy());
            let mut dir_str = clean.replace('"', "");
            if !dir_str.is_empty() && !dir_str.ends_with('\\') && !dir_str.ends_with('/') {
                if dir_str.contains('\\') || (dir_str.len() >= 2 && dir_str.as_bytes()[1] == b':') {
                    dir_str.push('\\');
                } else {
                    dir_str.push('/');
                }
            }
            if dir_str.is_empty() {
                trimmed.to_string()
            } else if trimmed.is_empty() {
                if use_regex {
                    format!("noregex:\"{dir_str}\"")
                } else {
                    format!("\"{dir_str}\"")
                }
            } else if use_regex {
                format!("noregex:\"{dir_str}\" regex:{trimmed}")
            } else {
                format!("\"{dir_str}\" <{trimmed}>")
            }
        }
        None => trimmed.to_string(),
    }
}

/// Encode `EVERYTHING_IPC_QUERY2` (packed 1-byte layout) + null-terminated UTF-16LE search string.
pub fn encode_query2_bytes(
    reply_hwnd: u32,
    reply_msg: u32,
    search_flags: u32,
    max_results: u32,
    search: &str,
) -> Vec<u8> {
    let utf16_len = search.encode_utf16().count() + 1;
    let mut buf = Vec::with_capacity(28 + utf16_len * 2);
    buf.extend_from_slice(&reply_hwnd.to_le_bytes());
    buf.extend_from_slice(&reply_msg.to_le_bytes());
    buf.extend_from_slice(&search_flags.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // offset
    buf.extend_from_slice(&max_results.to_le_bytes());
    buf.extend_from_slice(&EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME.to_le_bytes());
    buf.extend_from_slice(&EVERYTHING_IPC_SORT_NAME_ASCENDING.to_le_bytes());
    for unit in search.encode_utf16() {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

/// Encode legacy `EVERYTHING_IPC_QUERYW` (packed 1-byte layout) + null-terminated UTF-16LE query.
pub fn encode_query1_bytes(
    reply_hwnd: u32,
    reply_msg: u32,
    search_flags: u32,
    max_results: u32,
    search: &str,
) -> Vec<u8> {
    let utf16_len = search.encode_utf16().count() + 1;
    let mut buf = Vec::with_capacity(20 + utf16_len * 2);
    buf.extend_from_slice(&reply_hwnd.to_le_bytes());
    buf.extend_from_slice(&reply_msg.to_le_bytes());
    buf.extend_from_slice(&search_flags.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // offset
    buf.extend_from_slice(&max_results.to_le_bytes());
    for unit in search.encode_utf16() {
        buf.extend_from_slice(&unit.to_le_bytes());
    }
    buf.extend_from_slice(&0u16.to_le_bytes());
    buf
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let end = offset.checked_add(4)?;
    let slice = bytes.get(offset..end)?;
    Some(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_utf16z(bytes: &[u8], offset: usize) -> Option<String> {
    let slice = bytes.get(offset..)?;
    let mut units = Vec::new();
    for chunk in slice.as_chunks::<2>().0 {
        let u = u16::from_le_bytes(*chunk);
        if u == 0 {
            break;
        }
        units.push(u);
    }
    Some(String::from_utf16_lossy(&units))
}

/// Parse an `EVERYTHING_IPC_LIST2` response buffer requested with
/// `EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME`.
pub fn parse_list2_bytes(bytes: &[u8]) -> Vec<IndexedHit> {
    if bytes.len() < 20 {
        return Vec::new();
    }
    let Some(numitems) = read_u32_le(bytes, 4) else {
        return Vec::new();
    };
    let Some(request_flags) = read_u32_le(bytes, 12) else {
        return Vec::new();
    };
    if (request_flags & EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME) == 0 {
        return Vec::new();
    }
    let count = numitems as usize;
    let mut hits = Vec::with_capacity(count.min(4096));
    for i in 0..count {
        let Some(item_off) = 20usize.checked_add(i.saturating_mul(8)) else {
            break;
        };
        let (Some(flags), Some(data_off)) = (
            read_u32_le(bytes, item_off),
            read_u32_le(bytes, item_off + 4),
        ) else {
            break;
        };
        let data_off = data_off as usize;
        let Some(char_len) = read_u32_le(bytes, data_off) else {
            continue;
        };
        let Some(str_start) = data_off.checked_add(4) else {
            continue;
        };
        let Some(str_byte_len) = (char_len as usize).checked_mul(2) else {
            continue;
        };
        let Some(str_end) = str_start.checked_add(str_byte_len) else {
            continue;
        };
        let Some(str_bytes) = bytes.get(str_start..str_end) else {
            continue;
        };
        let units: Vec<u16> = str_bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let full = String::from_utf16_lossy(&units);
        if !full.is_empty() {
            hits.push(IndexedHit {
                path: PathBuf::from(full),
                is_dir: (flags & EVERYTHING_IPC_FOLDER) != 0,
            });
        }
    }
    hits
}

/// Parse a legacy `EVERYTHING_IPC_LISTW` response buffer.
pub fn parse_list1_bytes(bytes: &[u8]) -> Vec<IndexedHit> {
    if bytes.len() < 28 {
        return Vec::new();
    }
    let Some(numitems) = read_u32_le(bytes, 20) else {
        return Vec::new();
    };
    let count = numitems as usize;
    let mut hits = Vec::with_capacity(count.min(4096));
    for i in 0..count {
        let Some(item_off) = 28usize.checked_add(i.saturating_mul(12)) else {
            break;
        };
        let (Some(flags), Some(filename_off), Some(path_off)) = (
            read_u32_le(bytes, item_off),
            read_u32_le(bytes, item_off + 4),
            read_u32_le(bytes, item_off + 8),
        ) else {
            break;
        };
        let Some(filename) = read_utf16z(bytes, filename_off as usize) else {
            continue;
        };
        let path_part = read_utf16z(bytes, path_off as usize).unwrap_or_default();
        if filename.is_empty() && path_part.is_empty() {
            continue;
        }
        let full = if path_part.is_empty() {
            PathBuf::from(filename)
        } else {
            PathBuf::from(path_part).join(filename)
        };
        hits.push(IndexedHit {
            path: full,
            is_dir: (flags & EVERYTHING_IPC_FOLDER) != 0,
        });
    }
    hits
}

/// Pure-Rust Windows Everything IPC client (supports 1.4 and 1.5a instances, zero DLL).
/// Returns `None` cleanly on non-Windows platforms or when Everything is not running.
pub struct EverythingClient;

impl EverythingClient {
    pub fn is_available(instance: Option<&str>) -> bool {
        #[cfg(windows)]
        {
            !find_everything_hwnd(instance).is_null()
        }
        #[cfg(not(windows))]
        {
            let _ = instance;
            false
        }
    }

    pub fn search(query: &str, opts: EverythingQueryOptions<'_>) -> Option<Vec<IndexedHit>> {
        #[cfg(windows)]
        {
            search_windows_ipc(query, opts)
        }
        #[cfg(not(windows))]
        {
            let _ = (query, opts);
            None
        }
    }

    pub fn probe_and_search(
        query: &str,
        instance: Option<&str>,
        max_results: usize,
    ) -> Option<Vec<PathBuf>> {
        Self::search(
            query,
            EverythingQueryOptions {
                scope_dir: None,
                case_sensitive: false,
                use_regex: false,
                max_results,
                instance,
            },
        )
        .map(|hits| hits.into_iter().map(|h| h.path).collect())
    }
}

#[cfg(windows)]
fn find_everything_hwnd(custom_instance: Option<&str>) -> windows_sys::Win32::Foundation::HWND {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;

    let mut candidates = Vec::new();
    if let Some(inst) = custom_instance.filter(|s| !s.trim().is_empty()) {
        candidates.push(format!("EVERYTHING_TASKBAR_NOTIFICATION_({})", inst.trim()));
    }
    candidates.push("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)".to_string());
    candidates.push("EVERYTHING_TASKBAR_NOTIFICATION".to_string());

    for class_name in &candidates {
        let wide: Vec<u16> = OsStr::new(class_name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hwnd = unsafe { FindWindowW(wide.as_ptr(), ptr::null()) };
        if !hwnd.is_null() {
            return hwnd;
        }
    }
    ptr::null_mut()
}

#[cfg(windows)]
mod win_ipc {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use std::sync::Once;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetMessageW,
        GetWindowLongPtrW, KillTimer, RegisterClassW, SendMessageTimeoutW, SetTimer,
        SetWindowLongPtrW, TranslateMessage, GWLP_USERDATA, MSG, SMTO_ABORTIFHUNG, WM_COPYDATA,
        WM_TIMER, WNDCLASSW,
    };

    use super::{
        build_everything_query_string_ex, encode_query1_bytes, encode_query2_bytes,
        find_everything_hwnd, parse_list1_bytes, parse_list2_bytes, EverythingQueryOptions,
        IndexedHit, EVERYTHING_IPC_COPYDATAQUERYW, EVERYTHING_IPC_COPYDATA_QUERY2W,
        EVERYTHING_IPC_MATCHCASE, EVERYTHING_IPC_REGEX,
    };

    const REPLY_TAG: u32 = 0x5243_4556; // "RCEV"
    const CLASS_NAME: &str = "RustCommanderEverythingIpc";
    const TIMER_ID: usize = 1;

    struct ReplyState {
        expected_dw_data: usize,
        is_v2: bool,
        received: bool,
        timed_out: bool,
        hits: Vec<IndexedHit>,
    }

    static REGISTER_ONCE: Once = Once::new();

    unsafe extern "system" fn everything_ipc_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match msg {
            WM_COPYDATA => {
                let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ReplyState;
                if !state_ptr.is_null() && lparam != 0 {
                    let state = &mut *state_ptr;
                    let cds = &*(lparam as *const COPYDATASTRUCT);
                    if cds.dwData == state.expected_dw_data
                        && !cds.lpData.is_null()
                        && (cds.cbData as usize) <= (isize::MAX as usize)
                    {
                        let slice = std::slice::from_raw_parts(
                            cds.lpData as *const u8,
                            cds.cbData as usize,
                        );
                        state.hits = if state.is_v2 {
                            parse_list2_bytes(slice)
                        } else {
                            parse_list1_bytes(slice)
                        };
                        state.received = true;
                        return 1;
                    }
                }
                0
            }
            WM_TIMER => {
                if wparam == TIMER_ID {
                    let state_ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut ReplyState;
                    if !state_ptr.is_null() {
                        (*state_ptr).timed_out = true;
                    }
                    return 0;
                }
                DefWindowProcW(hwnd, msg, wparam, lparam)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }))
        .unwrap_or(0)
    }

    fn ensure_class_registered() -> (windows_sys::Win32::Foundation::HINSTANCE, Vec<u16>) {
        let class_w: Vec<u16> = OsStr::new(CLASS_NAME)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hinstance = unsafe { GetModuleHandleW(ptr::null()) };
        REGISTER_ONCE.call_once(|| unsafe {
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(everything_ipc_wnd_proc);
            wc.hInstance = hinstance;
            wc.lpszClassName = class_w.as_ptr();
            let _ = RegisterClassW(&wc);
        });
        (hinstance, class_w)
    }

    pub fn search_windows_ipc(
        query: &str,
        opts: EverythingQueryOptions<'_>,
    ) -> Option<Vec<IndexedHit>> {
        let target_hwnd = find_everything_hwnd(opts.instance);
        if target_hwnd.is_null() {
            return None;
        }
        let expr = build_everything_query_string_ex(query, opts.scope_dir, opts.use_regex);
        if expr.is_empty() {
            return Some(Vec::new());
        }

        let mut search_flags = 0u32;
        if opts.case_sensitive {
            search_flags |= EVERYTHING_IPC_MATCHCASE;
        }
        // When scoped with inline `noregex:"..." regex:...`, do not force global regex mode.
        if opts.use_regex && opts.scope_dir.is_none() {
            search_flags |= EVERYTHING_IPC_REGEX;
        }
        let max_results = opts.max_results.clamp(1, 10_000) as u32;

        let (hinstance, class_w) = ensure_class_registered();
        let empty_w: [u16; 1] = [0];
        let reply_hwnd = unsafe {
            CreateWindowExW(
                0,
                class_w.as_ptr(),
                empty_w.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                hinstance,
                ptr::null_mut(),
            )
        };
        if reply_hwnd.is_null() {
            return None;
        }

        let state_ptr = Box::into_raw(Box::new(ReplyState {
            expected_dw_data: REPLY_TAG as usize,
            is_v2: true,
            received: false,
            timed_out: false,
            hits: Vec::new(),
        }));
        let timer_id = unsafe {
            SetWindowLongPtrW(reply_hwnd, GWLP_USERDATA, state_ptr as isize);
            SetTimer(reply_hwnd, TIMER_ID, 1500, None)
        };
        if timer_id == 0 {
            unsafe {
                SetWindowLongPtrW(reply_hwnd, GWLP_USERDATA, 0);
                DestroyWindow(reply_hwnd);
                drop(Box::from_raw(state_ptr));
            }
            return None;
        }

        let reply_hwnd_u32 = reply_hwnd as usize as u32;
        let mut q2 =
            encode_query2_bytes(reply_hwnd_u32, REPLY_TAG, search_flags, max_results, &expr);
        let cds2 = COPYDATASTRUCT {
            dwData: EVERYTHING_IPC_COPYDATA_QUERY2W,
            cbData: q2.len() as u32,
            lpData: q2.as_mut_ptr() as *mut std::ffi::c_void,
        };
        let mut send_result: usize = 0;
        let mut sent = unsafe {
            SendMessageTimeoutW(
                target_hwnd,
                WM_COPYDATA,
                reply_hwnd as usize,
                &cds2 as *const COPYDATASTRUCT as isize,
                SMTO_ABORTIFHUNG,
                500,
                &mut send_result,
            ) != 0
                && send_result != 0
        };

        if !sent && !unsafe { (*state_ptr).received } {
            const REPLY_TAG_V1: usize = 0x5243_4531;
            unsafe {
                (*state_ptr).is_v2 = false;
                (*state_ptr).expected_dw_data = REPLY_TAG_V1;
            }
            let mut q1 = encode_query1_bytes(
                reply_hwnd_u32,
                REPLY_TAG_V1 as u32,
                search_flags,
                max_results,
                &expr,
            );
            let cds1 = COPYDATASTRUCT {
                dwData: EVERYTHING_IPC_COPYDATAQUERYW,
                cbData: q1.len() as u32,
                lpData: q1.as_mut_ptr() as *mut std::ffi::c_void,
            };
            send_result = 0;
            sent = unsafe {
                SendMessageTimeoutW(
                    target_hwnd,
                    WM_COPYDATA,
                    reply_hwnd as usize,
                    &cds1 as *const COPYDATASTRUCT as isize,
                    SMTO_ABORTIFHUNG,
                    500,
                    &mut send_result,
                ) != 0
                    && send_result != 0
            };
        }

        if sent && !unsafe { (*state_ptr).received || (*state_ptr).timed_out } {
            let mut msg: MSG = unsafe { std::mem::zeroed() };
            unsafe {
                while !(*state_ptr).received && !(*state_ptr).timed_out {
                    let ret = GetMessageW(&mut msg, reply_hwnd, 0, 0);
                    if ret <= 0 {
                        break;
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        }

        let state = unsafe {
            KillTimer(reply_hwnd, TIMER_ID);
            SetWindowLongPtrW(reply_hwnd, GWLP_USERDATA, 0);
            DestroyWindow(reply_hwnd);
            Box::from_raw(state_ptr)
        };

        if state.received {
            Some(state.hits)
        } else {
            None
        }
    }
}

#[cfg(windows)]
fn search_windows_ipc(query: &str, opts: EverythingQueryOptions<'_>) -> Option<Vec<IndexedHit>> {
    win_ipc::search_windows_ipc(query, opts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_utf16_bytes(out: &mut Vec<u8>, s: &str) {
        for u in s.encode_utf16() {
            out.extend_from_slice(&u.to_le_bytes());
        }
    }

    #[test]
    fn everything_probe_graceful_fallback() {
        #[cfg(not(windows))]
        assert_eq!(EverythingClient::probe_and_search("foo", None, 100), None);
    }

    #[test]
    fn build_query_string_quotes_and_slashes_scope() {
        assert_eq!(
            build_everything_query_string("report.pdf", None),
            "report.pdf"
        );
        assert_eq!(
            build_everything_query_string("报告", Some(Path::new(r"D:\Projects"))),
            "\"D:\\Projects\\\" <报告>"
        );
        assert_eq!(
            build_everything_query_string("a | b", Some(Path::new(r"\\?\D:\Projects"))),
            "\"D:\\Projects\\\" <a | b>"
        );
        assert_eq!(
            build_everything_query_string_ex(
                "^foo.*bar$",
                Some(Path::new(r"\\?\UNC\server\share")),
                true
            ),
            "noregex:\"\\\\server\\share\\\" regex:^foo.*bar$"
        );
        assert_eq!(
            build_everything_query_string("", Some(Path::new("/Users/me/Docs/"))),
            "\"/Users/me/Docs/\""
        );
    }

    #[test]
    fn encode_and_parse_query2_list2_roundtrip_unicode() {
        let q = encode_query2_bytes(0x1234, 0x5678, EVERYTHING_IPC_MATCHCASE, 50, "报告.pdf");
        assert_eq!(read_u32_le(&q, 0), Some(0x1234));
        assert_eq!(read_u32_le(&q, 4), Some(0x5678));
        assert_eq!(read_u32_le(&q, 8), Some(EVERYTHING_IPC_MATCHCASE));
        assert_eq!(read_u32_le(&q, 16), Some(50));
        assert_eq!(
            read_u32_le(&q, 20),
            Some(EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME)
        );
        assert_eq!(read_utf16z(&q, 28).as_deref(), Some("报告.pdf"));

        // Build synthetic EVERYTHING_IPC_LIST2 with 1 file and 1 folder
        let p1 = r"D:\文档\报告.pdf";
        let p2 = r"D:\工作目录";
        let off1 = 20 + 2 * 8; // header(20) + 2 items(8 each)
        let mut buf = Vec::new();
        buf.extend_from_slice(&2u32.to_le_bytes()); // totitems
        buf.extend_from_slice(&2u32.to_le_bytes()); // numitems
        buf.extend_from_slice(&0u32.to_le_bytes()); // offset
        buf.extend_from_slice(&EVERYTHING_IPC_QUERY2_REQUEST_FULL_PATH_AND_NAME.to_le_bytes());
        buf.extend_from_slice(&EVERYTHING_IPC_SORT_NAME_ASCENDING.to_le_bytes());

        let mut payload = Vec::new();
        let p1_units = p1.encode_utf16().count() as u32;
        let data_off1 = off1 as u32;
        payload.extend_from_slice(&p1_units.to_le_bytes());
        push_utf16_bytes(&mut payload, p1);
        payload.extend_from_slice(&0u16.to_le_bytes());

        let data_off2 = (off1 + payload.len()) as u32;
        let p2_units = p2.encode_utf16().count() as u32;
        payload.extend_from_slice(&p2_units.to_le_bytes());
        push_utf16_bytes(&mut payload, p2);
        payload.extend_from_slice(&0u16.to_le_bytes());

        // item 0: file
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&data_off1.to_le_bytes());
        // item 1: folder
        buf.extend_from_slice(&EVERYTHING_IPC_FOLDER.to_le_bytes());
        buf.extend_from_slice(&data_off2.to_le_bytes());
        buf.extend_from_slice(&payload);

        let hits = parse_list2_bytes(&buf);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].path, PathBuf::from(p1));
        assert!(!hits[0].is_dir);
        assert_eq!(hits[1].path, PathBuf::from(p2));
        assert!(hits[1].is_dir);

        // Truncated input must never panic
        assert!(parse_list2_bytes(&buf[..10]).is_empty());
        assert!(parse_list2_bytes(&buf[..off1 + 2]).is_empty());
    }

    #[test]
    fn encode_and_parse_query1_list1() {
        let q = encode_query1_bytes(1, 2, 0, 20, "foo");
        assert_eq!(q.len(), 20 + 4 * 2);
        assert_eq!(read_utf16z(&q, 20).as_deref(), Some("foo"));

        // Build synthetic EVERYTHING_IPC_LISTW with 1 item
        let mut buf = Vec::new();
        for v in [0u32, 1, 1, 0, 1, 1, 0] {
            buf.extend_from_slice(&v.to_le_bytes());
        }
        let header_and_items = 28 + 12;
        let path_str = "/tmp/dir";
        let file_str = "hello.txt";
        let mut payload = Vec::new();
        let path_off = header_and_items as u32;
        push_utf16_bytes(&mut payload, path_str);
        payload.extend_from_slice(&0u16.to_le_bytes());
        let file_off = (header_and_items + payload.len()) as u32;
        push_utf16_bytes(&mut payload, file_str);
        payload.extend_from_slice(&0u16.to_le_bytes());

        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&file_off.to_le_bytes());
        buf.extend_from_slice(&path_off.to_le_bytes());
        buf.extend_from_slice(&payload);

        let hits = parse_list1_bytes(&buf);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].path, PathBuf::from(path_str).join(file_str));
        assert!(!hits[0].is_dir);
    }
}
