//! Transfer and archive queue state (UI-agnostic).

use std::collections::VecDeque;
use std::path::PathBuf;

use flume::Sender;
use rc_core::{ArchiveProgress, ConflictDecision, ConflictInfo, TransferKind, TransferProgress};

/// A queued copy/move request waiting for the current active transfer to finish.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedTransfer {
    pub kind: TransferKind,
    pub sources: Vec<PathBuf>,
    pub dst_dir: PathBuf,
}

/// Active transfer bookkeeping shown in the status bar.
#[derive(Debug, Clone)]
pub struct ActiveTransferState {
    pub job_id: u64,
    pub progress: TransferProgress,
    pub sources: Vec<PathBuf>,
    pub dst_dir: PathBuf,
}

/// Active archive compress/extract bookkeeping shown in the status bar.
#[derive(Debug, Clone)]
pub struct ActiveArchiveState {
    pub generation: u64,
    pub progress: ArchiveProgress,
    pub target_dir: PathBuf,
}

/// A pending file conflict waiting for user resolution.
#[derive(Debug, Clone)]
pub struct PendingConflict {
    pub info: ConflictInfo,
    pub respond: Sender<ConflictDecision>,
}

/// All in-flight transfer/archive state owned by `AppState`.
#[derive(Debug, Default)]
pub struct TransferState {
    pub active: Option<ActiveTransferState>,
    pub queue: VecDeque<QueuedTransfer>,
    pub pending_conflicts: VecDeque<PendingConflict>,
    pub active_archive: Option<ActiveArchiveState>,
}
