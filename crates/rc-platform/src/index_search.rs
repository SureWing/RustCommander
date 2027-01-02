use std::path::Path;
use std::sync::atomic::AtomicBool;

#[cfg(windows)]
use crate::everything::{EverythingClient, EverythingQueryOptions};
use crate::everything::{IndexBackend, IndexedHit};

/// Build a macOS Spotlight `mdfind` predicate targeting `kMDItemFSName`.
pub fn build_spotlight_predicate(query: &str, case_sensitive: bool) -> Option<String> {
    let modifier = if case_sensitive { "" } else { "cd" };
    let mut clauses = Vec::new();
    for term in query.split_whitespace() {
        if term.is_empty() {
            continue;
        }
        let escaped = term.replace('\\', "\\\\").replace('"', "\\\"");
        let pattern = if escaped.contains('*') || escaped.contains('?') {
            escaped
        } else {
            format!("*{escaped}*")
        };
        clauses.push(format!("kMDItemFSName == \"{pattern}\"{modifier}"));
    }
    if clauses.is_empty() {
        None
    } else {
        Some(clauses.join(" && "))
    }
}

/// Detect the fastest available cross-directory index engine on this machine.
pub fn detect_index_backend(everything_instance: Option<&str>) -> Option<IndexBackend> {
    #[cfg(windows)]
    {
        EverythingClient::is_available(everything_instance).then_some(IndexBackend::Everything)
    }
    #[cfg(target_os = "macos")]
    {
        let _ = everything_instance;
        Some(IndexBackend::Spotlight)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let _ = everything_instance;
        find_locate_binary().map(|_| IndexBackend::Plocate)
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
fn find_locate_binary() -> Option<std::path::PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path_var = std::env::var_os("PATH")?;
    for name in ["plocate", "locate"] {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(name);
            if candidate.is_file()
                && std::fs::metadata(&candidate)
                    .map(|m| (m.permissions().mode() & 0o111) != 0)
                    .unwrap_or(false)
            {
                return Some(candidate);
            }
        }
    }
    None
}

/// Execute an indexed cross-directory filename query using the platform backend:
/// - Windows: pure-Rust Everything IPC (`1.5a` / `1.4` / custom instance)
/// - macOS: native Spotlight (`mdfind`)
/// - Linux: `plocate` / `locate` (when installed & indexed)
///
/// Returns `None` when no index backend is available or the query is unsupported (e.g. regex on mdfind).
pub fn search_index(
    query: &str,
    scope_dir: Option<&Path>,
    case_sensitive: bool,
    use_regex: bool,
    max_results: usize,
    everything_instance: Option<&str>,
    cancel: &AtomicBool,
) -> Option<(IndexBackend, Vec<IndexedHit>)> {
    if max_results == 0 {
        return detect_index_backend(everything_instance).map(|b| (b, Vec::new()));
    }
    #[cfg(windows)]
    {
        let _ = cancel;
        let hits = EverythingClient::search(
            query,
            EverythingQueryOptions {
                scope_dir,
                case_sensitive,
                use_regex,
                max_results,
                instance: everything_instance,
            },
        )?;
        Some((IndexBackend::Everything, hits))
    }
    #[cfg(target_os = "macos")]
    {
        use std::ffi::OsStr;
        use std::io::{BufRead, BufReader};
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;
        use std::process::{Command, Stdio};
        use std::sync::atomic::Ordering;

        let _ = everything_instance;
        if use_regex {
            return None;
        }
        let predicate = build_spotlight_predicate(query, case_sensitive)?;
        let mut cmd = Command::new("mdfind");
        cmd.arg("-0");
        if let Some(dir) = scope_dir {
            cmd.arg("-onlyin").arg(dir);
        }
        cmd.arg(predicate)
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().ok()?;
        let stdout = child.stdout.take()?;
        let reader = BufReader::new(stdout);
        let mut hits = Vec::with_capacity(max_results.min(256));
        for record in reader.split(b'\0') {
            if cancel.load(Ordering::Relaxed) || hits.len() >= max_results {
                let _ = child.kill();
                break;
            }
            let Ok(bytes) = record else {
                continue;
            };
            if bytes.is_empty() {
                continue;
            }
            let path = PathBuf::from(OsStr::from_bytes(&bytes));
            let is_dir = std::fs::symlink_metadata(&path)
                .map(|m| m.is_dir())
                .unwrap_or(false);
            hits.push(IndexedHit { path, is_dir });
        }
        let status = child.wait().ok()?;
        if !status.success() && !cancel.load(Ordering::Relaxed) && hits.is_empty() {
            return None;
        }
        Some((IndexBackend::Spotlight, hits))
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::ffi::OsStr;
        use std::io::{BufRead, BufReader};
        use std::os::unix::ffi::OsStrExt;
        use std::path::PathBuf;
        use std::process::{Command, Stdio};
        use std::sync::atomic::Ordering;

        let _ = everything_instance;
        if use_regex {
            return None;
        }
        let terms: Vec<&str> = query.split_whitespace().filter(|s| !s.is_empty()).collect();
        if terms.is_empty() {
            return None;
        }
        let bin = find_locate_binary()?;
        let mut cmd = Command::new(bin);
        cmd.arg("-0").arg("-b");
        if !case_sensitive {
            cmd.arg("-i");
        }
        // Only apply a global `-l` cap when not client-side filtering by `scope_dir`
        // or multi-term AND (GNU `locate` ORs multiple positional terms).
        if scope_dir.is_none() && terms.len() == 1 {
            cmd.arg("-l").arg(max_results.to_string());
        }
        let terms_lower: Vec<String> = if case_sensitive {
            Vec::new()
        } else {
            terms.iter().map(|t| t.to_lowercase()).collect()
        };
        cmd.arg("--");
        for t in &terms {
            cmd.arg(t);
        }
        cmd.stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = cmd.spawn().ok()?;
        let stdout = child.stdout.take()?;
        let reader = BufReader::new(stdout);
        let mut hits = Vec::with_capacity(max_results.min(256));
        for record in reader.split(b'\0') {
            if cancel.load(Ordering::Relaxed) || hits.len() >= max_results {
                let _ = child.kill();
                break;
            }
            let Ok(bytes) = record else {
                continue;
            };
            if bytes.is_empty() {
                continue;
            }
            let path = PathBuf::from(OsStr::from_bytes(&bytes));
            if let Some(dir) = scope_dir {
                if !path.starts_with(dir) {
                    continue;
                }
            }
            if terms.len() > 1 {
                let name = path
                    .file_name()
                    .map(|n| n.to_string_lossy())
                    .unwrap_or_default();
                let matches_all = if case_sensitive {
                    terms.iter().all(|t| name.contains(t))
                } else {
                    let name_lower = name.to_lowercase();
                    terms_lower.iter().all(|t| name_lower.contains(t.as_str()))
                };
                if !matches_all {
                    continue;
                }
            }
            let is_dir = std::fs::symlink_metadata(&path)
                .map(|m| m.is_dir())
                .unwrap_or(false);
            hits.push(IndexedHit { path, is_dir });
        }
        let status = child.wait().ok()?;
        // plocate/locate exit with status 1 when there are simply no matches.
        let cancelled = cancel.load(Ordering::Relaxed);
        if !status.success() && status.code() != Some(1) && !cancelled && hits.is_empty() {
            return None;
        }
        Some((IndexBackend::Plocate, hits))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spotlight_predicate_handles_unicode_wildcards_and_escaping() {
        assert_eq!(build_spotlight_predicate("   ", false), None);
        assert_eq!(
            build_spotlight_predicate("报告 *.pdf", false).as_deref(),
            Some("kMDItemFSName == \"*报告*\"cd && kMDItemFSName == \"*.pdf\"cd")
        );
        assert_eq!(
            build_spotlight_predicate("a\"b\\c", true).as_deref(),
            Some("kMDItemFSName == \"*a\\\"b\\\\c*\"")
        );
    }
}
