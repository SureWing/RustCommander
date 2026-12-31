use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DriveKind {
    Fixed,
    Removable,
    Network,
    Optical,
    RamDisk,
    Root,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriveInfo {
    pub label: String,
    pub path: PathBuf,
    pub kind: DriveKind,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

/// Enumerate drives/mount points (call off the UI thread so offline network mounts never block).
pub fn list_drives() -> Vec<DriveInfo> {
    #[cfg(windows)]
    {
        list_drives_windows()
    }
    #[cfg(target_os = "macos")]
    {
        list_drives_macos()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        list_drives_linux()
    }
}

#[cfg(windows)]
fn list_drives_windows() -> Vec<DriveInfo> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives,
    };

    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if (mask & (1 << i)) == 0 {
            continue;
        }
        let letter = (b'A' + i as u8) as char;
        let root_str = format!("{letter}:\\");
        let wide: Vec<u16> = OsStr::new(&root_str)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let kind = match unsafe { GetDriveTypeW(wide.as_ptr()) } {
            2 => DriveKind::Removable,
            3 => DriveKind::Fixed,
            4 => DriveKind::Network,
            5 => DriveKind::Optical,
            6 => DriveKind::RamDisk,
            _ => DriveKind::Unknown,
        };
        let (free_bytes, total_bytes) = if kind == DriveKind::Network {
            (None, None) // Avoid blocking on offline network shares.
        } else {
            let mut free_avail = 0u64;
            let mut total = 0u64;
            let mut free = 0u64;
            let ok = unsafe {
                GetDiskFreeSpaceExW(wide.as_ptr(), &mut free_avail, &mut total, &mut free)
            };
            if ok != 0 {
                (Some(free_avail), Some(total))
            } else {
                (None, None)
            }
        };
        out.push(DriveInfo {
            label: format!("{letter}:"),
            path: PathBuf::from(root_str),
            kind,
            free_bytes,
            total_bytes,
        });
    }
    out
}

#[cfg(unix)]
fn unix_disk_space(path: &std::path::Path) -> (Option<u64>, Option<u64>) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let Ok(cstr) = CString::new(path.as_os_str().as_bytes()) else {
        return (None, None);
    };
    let mut st: libc::statvfs = unsafe { std::mem::zeroed() };
    let rc = unsafe { libc::statvfs(cstr.as_ptr(), &mut st) };
    if rc != 0 {
        return (None, None);
    }
    #[allow(clippy::unnecessary_cast)]
    let block = if st.f_frsize > 0 {
        st.f_frsize as u64
    } else {
        st.f_bsize as u64
    };
    #[allow(clippy::unnecessary_cast)]
    let free = (st.f_bavail as u64).saturating_mul(block);
    #[allow(clippy::unnecessary_cast)]
    let total = (st.f_blocks as u64).saturating_mul(block);
    (Some(free), Some(total))
}

#[cfg(all(unix, not(target_os = "macos")))]
fn list_drives_linux() -> Vec<DriveInfo> {
    let root_path = PathBuf::from("/");
    let (root_free, root_total) = unix_disk_space(&root_path);
    let mut out = vec![DriveInfo {
        label: "/".to_string(),
        path: root_path,
        kind: DriveKind::Root,
        free_bytes: root_free,
        total_bytes: root_total,
    }];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let (free_bytes, total_bytes) = unix_disk_space(&home);
        out.push(DriveInfo {
            label: "Home".to_string(),
            path: home,
            kind: DriveKind::Fixed,
            free_bytes,
            total_bytes,
        });
    }
    if let Ok(mounts) = std::fs::read_to_string("/proc/mounts") {
        for line in mounts.lines() {
            let mut cols = line.split_whitespace();
            let (_dev, raw_mnt, fstype) = match (cols.next(), cols.next(), cols.next()) {
                (Some(d), Some(m), Some(t)) => (d, m, t),
                _ => continue,
            };
            let mnt = unescape_proc_mount(raw_mnt);
            if (mnt.starts_with("/media/")
                || mnt.starts_with("/mnt/")
                || mnt.starts_with("/run/media/"))
                && !out.iter().any(|d| d.path == std::path::Path::new(&mnt))
            {
                let p = PathBuf::from(&mnt);
                let label = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| mnt.clone());
                let is_network = matches!(
                    fstype,
                    "nfs" | "nfs4" | "cifs" | "smbfs" | "sshfs" | "afpfs" | "webdav"
                );
                // Avoid blocking on unreachable network mounts.
                let (free_bytes, total_bytes) = if is_network {
                    (None, None)
                } else {
                    unix_disk_space(&p)
                };
                out.push(DriveInfo {
                    label,
                    path: p,
                    kind: if is_network {
                        DriveKind::Network
                    } else {
                        DriveKind::Removable
                    },
                    free_bytes,
                    total_bytes,
                });
            }
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn unescape_proc_mount(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let bytes = raw.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 3 < bytes.len() {
            if let Ok(oct) = std::str::from_utf8(&bytes[i + 1..i + 4]) {
                if let Ok(val) = u8::from_str_radix(oct, 8) {
                    out.push(val as char);
                    i += 4;
                    continue;
                }
            }
        }
        let ch = raw[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

#[cfg(target_os = "macos")]
fn list_drives_macos() -> Vec<DriveInfo> {
    let root_path = PathBuf::from("/");
    let (root_free, root_total) = unix_disk_space(&root_path);
    let mut out = vec![DriveInfo {
        label: "/".to_string(),
        path: root_path.clone(),
        kind: DriveKind::Root,
        free_bytes: root_free,
        total_bytes: root_total,
    }];
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let (free_bytes, total_bytes) = unix_disk_space(&home);
        out.push(DriveInfo {
            label: "Home".to_string(),
            path: home,
            kind: DriveKind::Fixed,
            free_bytes,
            total_bytes,
        });
    }
    if let Ok(rd) = std::fs::read_dir("/Volumes") {
        for entry in rd.flatten() {
            let p = entry.path();
            if std::fs::canonicalize(&p).is_ok_and(|c| c == root_path) {
                continue; // Skip symlink to `/` (e.g. Macintosh HD).
            }
            let (free_bytes, total_bytes) = unix_disk_space(&p);
            out.push(DriveInfo {
                label: entry.file_name().to_string_lossy().into_owned(),
                path: p,
                kind: DriveKind::Fixed,
                free_bytes,
                total_bytes,
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_drives_returns_at_least_one_root() {
        let drives = list_drives();
        assert!(!drives.is_empty());
    }
}
