//! Background peer jobs: process-wide registry, prompt/steer/kill
//! entry points, per-job store records, step-boundary completion
//! injection data, and daemon-shutdown child cleanup. A job owns one
//! ACP peer session; its turn task runs detached
//! (tokio::spawn) and hands the session back to the registry when idle.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use serde_json::Value;
use tokio_util::sync::CancellationToken;

use super::acp::AcpConn;
use super::session::PeerSession;
pub(super) use super::transcript::{open_private_append, transcript_path_for};

/// Peer event kinds, re-exported from the shared vocabulary.
pub use crate::kernel::types::kind::{
    PEER_REPORT as KIND_REPORT, PEER_SPAWN as KIND_SPAWN, PEER_TURN as KIND_TURN,
};

/// Most idle job entries kept in the registry before the least
/// recently used ones are evicted.
const MAX_JOBS: usize = 512;
/// Most pending completion reports kept per parent session.
const COMPLETED_PER_PARENT: usize = 64;

/// One finished peer turn awaiting step-boundary injection.
#[derive(Debug, Clone, PartialEq)]
pub struct CompletedPeer {
    /// Parent session to inject into.
    pub parent_sid: String,
    /// Peer job id.
    pub job_id: String,
    /// Peer template name.
    pub peer: String,
    /// completed | cancelled | error | stopReason passthrough.
    pub status: String,
    /// Assistant text summary of the turn.
    pub report: String,
    /// Transcript JSONL path.
    pub transcript_path: String,
    /// Normalized usage (external ledger shape).
    pub usage: Value,
}

pub(super) struct JobEntry {
    pub(super) peer: String,
    pub(super) parent_sid: String,
    pub(super) session: Option<PeerSession>,
    /// Native steer handle while the job is running.
    pub(super) steer: Option<AcpConn>,
    pub(super) running: bool,
    pub(super) cancel: Option<CancellationToken>,
    pub(super) queue: Vec<String>,
    /// Monotonic touch stamp for LRU eviction of idle entries.
    pub(super) touched: u64,
    /// Shutdown generation this job was started under; kill_all_children
    /// bumps the registry generation, so stale jobs may not respawn.
    pub(super) generation: u64,
}

#[derive(Default)]
pub(super) struct Registry {
    pub(super) jobs: HashMap<String, JobEntry>,
    pub(super) completed: Vec<CompletedPeer>,
    pub(super) seq: u64,
    pub(super) generation: u64,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

/// Push a completed turn, keeping the pending queue bounded per parent
/// session (the oldest report of that parent is dropped at the cap, so
/// one busy session cannot evict another session's reports).
pub(super) fn push_completed(reg: &mut Registry, done: CompletedPeer) {
    let same = reg
        .completed
        .iter()
        .filter(|c| c.parent_sid == done.parent_sid)
        .count();
    if same >= COMPLETED_PER_PARENT
        && let Some(pos) = reg
            .completed
            .iter()
            .position(|c| c.parent_sid == done.parent_sid)
    {
        reg.completed.remove(pos);
    }
    reg.completed.push(done);
}

pub(super) fn lock_registry() -> std::sync::MutexGuard<'static, Registry> {
    registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Remove least-recently-used idle entries until the registry has room
/// for one more job. Returns the removed entries so the caller drops
/// them (killing their children) outside the registry lock.
pub(super) fn evict_idle(reg: &mut Registry) -> Vec<JobEntry> {
    let mut evicted = Vec::new();
    while reg.jobs.len() >= MAX_JOBS {
        let oldest = reg
            .jobs
            .iter()
            .filter(|(_, e)| !e.running)
            .min_by_key(|(_, e)| e.touched)
            .map(|(id, _)| id.clone());
        let Some(id) = oldest else { break };
        if let Some(entry) = reg.jobs.remove(&id) {
            crate::kernel::jobs::remove(&id);
            evicted.push(entry);
        }
    }
    evicted
}

/// Register the kernel row as Queued the moment the peer slot is
/// reserved (before awaiting ACP start), so the parent can see the
/// job during the startup window. Replaces a terminal row (continue);
/// refused over a live row by register semantics.
pub(super) fn mirror_queued(job_id: &str, parent_sid: &str) {
    crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: job_id.to_owned(),
        kind: crate::kernel::jobs::JobKind::Peer,
        state: crate::kernel::jobs::JobState::Queued,
        name: String::new(),
        notify: true,
        owner_sid: parent_sid.to_owned(),
        timeout_ms: None,
    });
    crate::kernel::jobs::set_transcript(
        job_id,
        transcript_path_for(job_id).to_string_lossy().into_owned(),
    );
}

/// A failed start settles the Queued row Cancelled/Error so no zombie
/// Queued row satisfies the poll trigger forever.
pub(super) fn mirror_failed_start(job_id: &str) {
    if crate::kernel::jobs::transition(job_id, crate::kernel::jobs::JobState::Cancelled) {
        crate::kernel::jobs::set_outcome(job_id, crate::kernel::jobs::JobOutcome::Error);
    }
    crate::kernel::jobs::notify_completion();
}

/// Mirror a peer job entering the running state into kernel jobs.
/// Called at spawn_turn entry: raises a Queued startup/continue row
/// to Running, registers fresh when no row exists (direct-spawn test
/// paths), and never registers over a live row.
pub(super) fn mirror_registered(job_id: &str, parent_sid: &str) {
    use crate::kernel::jobs::JobState;
    match crate::kernel::jobs::get(job_id) {
        Some(d) if d.state == JobState::Queued => {
            crate::kernel::jobs::transition(job_id, JobState::Running);
        }
        Some(d) if d.state == JobState::Running => {}
        _ => {
            crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
                id: job_id.to_owned(),
                kind: crate::kernel::jobs::JobKind::Peer,
                state: JobState::Running,
                name: String::new(),
                notify: true,
                owner_sid: parent_sid.to_owned(),
                timeout_ms: None,
            });
        }
    }
    crate::kernel::jobs::set_transcript(
        job_id,
        transcript_path_for(job_id).to_string_lossy().into_owned(),
    );
}

/// Mirror one peer turn settling with no follow-up turn queued.
pub(super) fn mirror_settled(job_id: &str, status: &str) {
    let (state, outcome) = match status {
        "cancelled" => (
            crate::kernel::jobs::JobState::Cancelled,
            crate::kernel::jobs::JobOutcome::Killed,
        ),
        "error" => (
            crate::kernel::jobs::JobState::Done,
            crate::kernel::jobs::JobOutcome::Error,
        ),
        "max_tokens" | "maxTokens" => (
            crate::kernel::jobs::JobState::Done,
            crate::kernel::jobs::JobOutcome::MaxTokens,
        ),
        _ => (
            crate::kernel::jobs::JobState::Done,
            crate::kernel::jobs::JobOutcome::Ok,
        ),
    };
    if crate::kernel::jobs::transition(job_id, state) {
        crate::kernel::jobs::set_outcome(job_id, outcome);
    }
    crate::kernel::jobs::notify_completion();
}

/// Mirror an abnormal peer settle (shutdown, stale generation, guard).
pub(super) fn mirror_cancelled(job_id: &str, outcome: crate::kernel::jobs::JobOutcome) {
    if crate::kernel::jobs::transition(job_id, crate::kernel::jobs::JobState::Cancelled) {
        crate::kernel::jobs::set_outcome(job_id, outcome);
    }
    crate::kernel::jobs::notify_completion();
}
