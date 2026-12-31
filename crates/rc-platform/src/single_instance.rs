use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::thread;

use interprocess::local_socket::{
    prelude::*, GenericFilePath, GenericNamespaced, ListenerOptions, Name, NameType, Stream,
};
use serde::{Deserialize, Serialize};

use crate::PlatformError;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InstanceMessage {
    pub paths: Vec<PathBuf>,
    #[serde(default)]
    pub select: bool,
    #[serde(default)]
    pub new_tab: bool,
}

pub struct SingleInstanceGuard {
    _listener_thread: thread::JoinHandle<()>,
    pub incoming: Option<Receiver<InstanceMessage>>,
    socket_key: String,
}

fn socket_key_for_config(config_dir: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    config_dir.to_string_lossy().hash(&mut hasher);
    format!("rustcommander-{:016x}.sock", hasher.finish())
}

fn make_name(key: &str) -> Result<Name<'_>, PlatformError> {
    if GenericNamespaced::is_supported() {
        key.to_ns_name::<GenericNamespaced>()
            .map_err(|e| PlatformError::Ipc(e.to_string()))
    } else {
        let path = std::env::temp_dir().join(key);
        path.to_fs_name::<GenericFilePath>()
            .map_err(|e| PlatformError::Ipc(e.to_string()))
    }
}

impl SingleInstanceGuard {
    /// Try claiming the primary instance slot for `config_dir`.
    /// Returns `Ok(Some(guard))` if primary, or `Ok(None)` if forwarded to an active instance.
    pub fn acquire_or_forward(
        config_dir: &Path,
        msg: &InstanceMessage,
    ) -> Result<Option<Self>, PlatformError> {
        let key = socket_key_for_config(config_dir);
        Self::acquire_or_forward_with_key(&key, msg)
    }

    pub fn acquire_or_forward_with_key(
        key: &str,
        msg: &InstanceMessage,
    ) -> Result<Option<Self>, PlatformError> {
        let name = make_name(key)?;
        if let Ok(mut stream) = Stream::connect(name.clone()) {
            let line = serde_json_line(msg);
            let _ = stream.write_all(line.as_bytes());
            let _ = stream.flush();
            return Ok(None);
        }

        // Remove stale Unix socket file if needed before binding.
        if !GenericNamespaced::is_supported() {
            let _ = std::fs::remove_file(std::env::temp_dir().join(key));
        }

        let listener = ListenerOptions::new()
            .name(name)
            .create_sync()
            .map_err(|e| PlatformError::Ipc(e.to_string()))?;

        let (tx, rx) = mpsc::channel();
        let socket_key = key.to_string();
        let handle = thread::spawn(move || {
            use std::io::Read;
            const MAX_IPC_LINE_BYTES: u64 = 128 * 1024;
            for conn in listener.incoming().flatten() {
                let mut reader = BufReader::new(conn).take(MAX_IPC_LINE_BYTES);
                let mut line = String::new();
                if reader.read_line(&mut line).is_ok() {
                    if let Some(parsed) = parse_json_line(&line) {
                        if tx.send(parsed).is_err() {
                            break;
                        }
                    }
                }
            }
        });

        Ok(Some(Self {
            _listener_thread: handle,
            incoming: Some(rx),
            socket_key,
        }))
    }

    pub fn take_incoming(&mut self) -> Option<Receiver<InstanceMessage>> {
        self.incoming.take()
    }

    pub fn socket_key(&self) -> &str {
        &self.socket_key
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        if !GenericNamespaced::is_supported() {
            let _ = std::fs::remove_file(std::env::temp_dir().join(&self.socket_key));
        }
    }
}

// Lightweight line protocol avoids pulling serde_json just for one message struct.
fn serde_json_line(msg: &InstanceMessage) -> String {
    let mut fields = Vec::with_capacity(msg.paths.len() + 3);
    fields.push("v2".to_string());
    fields.push(if msg.select { "1" } else { "0" }.to_string());
    fields.push(if msg.new_tab { "1" } else { "0" }.to_string());
    for p in &msg.paths {
        fields.push(p.to_string_lossy().replace(['\t', '\n'], " "));
    }
    format!("{}\n", fields.join("\t"))
}

fn parse_json_line(line: &str) -> Option<InstanceMessage> {
    let trimmed = line.trim_end_matches(['\r', '\n']);
    if trimmed.is_empty() {
        return Some(InstanceMessage::default());
    }
    let parts: Vec<&str> = trimmed.split('\t').collect();
    if parts.first() == Some(&"v2") && parts.len() >= 3 {
        let select = parts[1] == "1";
        let new_tab = parts[2] == "1";
        let paths = parts[3..]
            .iter()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .collect();
        return Some(InstanceMessage {
            paths,
            select,
            new_tab,
        });
    }
    let paths = parts.into_iter().map(PathBuf::from).collect();
    Some(InstanceMessage {
        paths,
        select: false,
        new_tab: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_instance_forwards_paths_to_primary() {
        let key = format!("rc-test-{}.sock", uuid::Uuid::new_v4());
        let primary =
            SingleInstanceGuard::acquire_or_forward_with_key(&key, &InstanceMessage::default())
                .unwrap()
                .expect("first launch should become primary");

        let forwarded = SingleInstanceGuard::acquire_or_forward_with_key(
            &key,
            &InstanceMessage {
                paths: vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")],
                select: true,
                new_tab: true,
            },
        )
        .unwrap();
        assert!(forwarded.is_none());

        let msg = primary
            .incoming
            .as_ref()
            .unwrap()
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap();
        assert_eq!(
            msg.paths,
            vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")]
        );
        assert!(msg.select);
        assert!(msg.new_tab);
    }

    #[test]
    fn parse_legacy_ipc_line() {
        let msg = parse_json_line("/tmp/foo\t/tmp/bar\n").unwrap();
        assert_eq!(
            msg.paths,
            vec![PathBuf::from("/tmp/foo"), PathBuf::from("/tmp/bar")]
        );
        assert!(!msg.select);
        assert!(!msg.new_tab);
    }
}
