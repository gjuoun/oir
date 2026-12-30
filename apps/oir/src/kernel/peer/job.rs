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
    PEER_MESSAGE as KIND_MESSAGE, PEER_REPORT as KIND_REPORT, PEER_SPAWN as KIND_SPAWN,
    PEER_TOOL as KIND_TOOL, PEER_TURN as KIND_TURN,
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
    pub name: String,
    pub outcome: crate::kernel::jobs::JobOutcome,
    /// Assistant text summary of the turn.
    pub report: String,
    /// Transcript JSONL path.
    pub transcript_path: String,
    /// Normalized usage (external ledger shape).
    pub usage: Value,
    /// Whether this report may wake the parent runner (peer jobs are
    /// notify=true; owner-stopped is gated by the parent runner token).
    pub wake: bool,
}

pub(super) struct JobEntry {
    pub(super) peer: String,
    pub(super) name: String,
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
    /// Set by the timeout watcher before it cancels the current turn.
    pub(super) timed_out: bool,
    /// Cancellation handle for the job's deadline watcher task.
    pub(super) watcher_done: Option<CancellationToken>,
    /// Terminal round decided under Lock 1; still running=true until
    /// Lock 2 commits the final report and session hand-back.
    pub(super) settling: bool,
}

/// Optional positive integer timeout_ms argument for peer_prompt.
pub(super) fn timeout_arg(input: &Value) -> Result<Option<u64>, String> {
    match input.get("timeout_ms") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64() {
            Some(ms) if crate::kernel::jobs::valid_timeout_ms(ms) => Ok(Some(ms)),
            _ => Err(format!(
                "timeout_ms must be a positive integer within bounds (got {v})"
            )),
        },
    }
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
        let evicted = reg.completed.remove(pos);
        if evicted.wake {
            crate::kernel::jobs::note_wake_taken(&evicted.job_id);
        }
    }
    if done.wake {
        crate::kernel::jobs::note_pending_wake(&done.job_id, &done.parent_sid, true);
    }
    reg.completed.push(done);
    // S2: no notify here. Callers mirror the terminal jobs row
    // first (still under the peer lock), then notify both the
    // peer and jobs waiters after releasing it.
}

/// Drop stale uninjected peer reports for job_id only while its entry is
/// still running; terminal rows keep their report (B2).
pub(crate) fn discard_completed_if_live(job_id: &str) -> bool {
    let mut reg = lock_registry();
    if !reg.jobs.get(job_id).is_some_and(|e| e.running) {
        return false;
    }
    let before = reg.completed.len();
    reg.completed.retain(|c| c.job_id != job_id);
    crate::kernel::jobs::drop_pending_wake(job_id);
    reg.completed.len() < before
}

/// Drop every uninjected peer report destined to a torn-down parent (B3).
pub(crate) fn discard_for_parent(parent_sid: &str) -> usize {
    let mut reg = lock_registry();
    let removed: Vec<String> = reg
        .completed
        .iter()
        .filter(|c| c.parent_sid == parent_sid)
        .map(|c| c.job_id.clone())
        .collect();
    let count = removed.len();
    reg.completed.retain(|c| c.parent_sid != parent_sid);
    for id in &removed {
        crate::kernel::jobs::drop_pending_wake(id);
    }
    count
}

/// Test-only gate serializing tests that register real peer jobs
/// against the process-global registry/slot cap.
#[cfg(test)]
#[must_use]
pub fn job_test_gate() -> &'static Mutex<()> {
    static GATE: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| Mutex::new(()))
}

/// Number of currently running peer jobs (tests/diagnostics).
#[must_use]
pub fn running_count() -> usize {
    lock_registry().jobs.values().filter(|e| e.running).count()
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

/// Map a settled peer status to a job outcome. The session layer
/// normalizes end_turn/empty stopReasons to "completed"; any other
/// non-empty stopReason (max_turn_requests, refusal, ...) is an error.
pub(super) fn peer_outcome(status: &str) -> crate::kernel::jobs::JobOutcome {
    use crate::kernel::jobs::JobOutcome;
    match status {
        "" | "completed" | "end_turn" => JobOutcome::Ok,
        "max_tokens" => JobOutcome::MaxTokens,
        "cancelled" => JobOutcome::Killed,
        "timeout" => JobOutcome::Timeout,
        _ => JobOutcome::Error,
    }
}

/// Mirror a peer job entering the running state into kernel jobs.
/// Called at spawn_turn entry in job_run.rs (start and continue both
/// route through spawn_turn; the row is raised from Queued when it
/// exists, registered fresh otherwise).
pub(super) fn mirror_registered(job_id: &str, parent_sid: &str, name: &str) {
    use crate::kernel::jobs::JobState;
    let live = matches!(
        crate::kernel::jobs::get(job_id).map(|d| d.state),
        Some(JobState::Queued | JobState::Running)
    );
    if live {
        crate::kernel::jobs::transition(job_id, JobState::Running);
    } else {
        crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
            id: job_id.to_owned(),
            kind: crate::kernel::jobs::JobKind::Peer,
            state: JobState::Running,
            name: name.to_owned(),
            notify: true,
            owner_sid: parent_sid.to_owned(),
            timeout_ms: None,
        });
    }
    crate::kernel::jobs::set_transcript(
        job_id,
        transcript_path_for(job_id).to_string_lossy().into_owned(),
    );
}

/// Mirror one peer turn settling with no follow-up turn queued.
pub(super) fn mirror_settled(job_id: &str, status: &str) {
    let outcome = peer_outcome(status);
    let state = if matches!(
        outcome,
        crate::kernel::jobs::JobOutcome::Killed | crate::kernel::jobs::JobOutcome::Timeout
    ) {
        crate::kernel::jobs::JobState::Cancelled
    } else {
        crate::kernel::jobs::JobState::Done
    };
    if crate::kernel::jobs::transition(job_id, state) {
        crate::kernel::jobs::set_outcome(job_id, outcome);
    }
    // S2: caller notifies (peer + jobs) after releasing the peer lock.
}

/// Mirror an abnormal peer settle (shutdown, stale generation, guard).
pub(super) fn mirror_cancelled(job_id: &str, outcome: crate::kernel::jobs::JobOutcome) {
    if crate::kernel::jobs::transition(job_id, crate::kernel::jobs::JobState::Cancelled) {
        crate::kernel::jobs::set_outcome(job_id, outcome);
    }
    // S2: caller notifies (peer + jobs) after releasing the peer lock.
}
