use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use tokio_util::sync::CancellationToken;

use super::view::{detail_of, row_of};

pub use super::types::{
    ClaimOutcome, CompletedAgent, JobDetail, JobKind, JobOutcome, JobRow, JobSpec, JobState,
    SteerHandle, WaitState, WakeCheck,
};

/// Most terminal agent rows kept before the oldest are evicted (L2).
const MAX_AGENT_ROWS: usize = 512;
/// Most pending completed reports kept per parent (L2, mirrors peer).
pub(super) const COMPLETED_PER_PARENT: usize = 64;
#[allow(clippy::struct_excessive_bools)]
pub(super) struct Entry {
    pub(super) kind: JobKind,
    pub(super) state: JobState,
    pub(super) started: Instant,
    pub(super) finished_elapsed_ms: Option<u64>,
    pub(super) name: String,
    pub(super) notify: bool,
    pub(super) owner_sid: String,
    pub(super) tail: String,
    pub(super) outcome: Option<JobOutcome>,
    pub(super) exit_code: Option<i32>,
    pub(super) transcript: Option<String>,
    pub(super) timeout_ms: Option<u64>,
    pub(super) cancel: Option<CancellationToken>,
    pub(super) steer: Option<SteerHandle>,
    pub(super) seq: u64,
    /// Set by `claim` (atomic continue): a claimed Queued row is
    /// adopted by `submit` instead of being re-registered.
    pub(super) claimed: bool,
    /// External kill/stop won the race: timeout watchers must not fire.
    pub(super) cancelled: bool,
    /// Timeout claim won: further timeout watchers are no-ops.
    pub(super) timeout_fired: bool,
}

#[derive(Default)]
pub(super) struct Registry {
    pub(super) jobs: HashMap<String, Entry>,
    pub(super) completed: Vec<CompletedAgent>,
    /// job_id -> (owner_sid, uninjected wake-report count).
    pub(super) pending_wake: HashMap<String, (String, usize)>,
    pub(super) seq: u64,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

pub(super) fn lock() -> std::sync::MutexGuard<'static, Registry> {
    registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn allowed(from: JobState, to: JobState) -> bool {
    use JobState::{Cancelled, Done, Queued, Running};
    // Queued -> Done: settle paths that fail before Running (runtime
    // or lease creation failure, spawn failure) must still settle +
    // report instead of stranding the row Queued forever (B1).
    matches!(
        (from, to),
        (Queued, Running | Done | Cancelled) | (Running, Done | Cancelled)
    )
}

pub(super) fn is_live(state: JobState) -> bool {
    matches!(state, JobState::Queued | JobState::Running)
}

fn evict_terminal_agent_rows(reg: &mut Registry) {
    loop {
        let terminal_agent = reg
            .jobs
            .values()
            .filter(|e| e.kind == JobKind::Agent && !is_live(e.state))
            .count();
        if terminal_agent < MAX_AGENT_ROWS {
            return;
        }
        let oldest = reg
            .jobs
            .iter()
            .filter(|(_, e)| e.kind == JobKind::Agent && !is_live(e.state))
            .min_by_key(|(_, e)| e.seq)
            .map(|(id, _)| id.clone());
        match oldest {
            Some(id) => {
                reg.jobs.remove(&id);
                super::wake::drop_locked(reg, &id);
            }
            None => return,
        }
    }
}

/// Register a fresh row. Returns false (row untouched) when a live
/// row with this id already exists: registering must never cover a
/// queued/running row back to a fresh state (B1). A terminal row is
/// replaced. A row claimed via claim is adopted via take_claim.
pub fn register(spec: JobSpec) -> bool {
    let mut reg = lock();
    if reg.jobs.get(&spec.id).is_some_and(|e| is_live(e.state)) {
        return false;
    }
    if !spec.owner_sid.is_empty()
        && (super::timeout::owner_stopped(&spec.owner_sid)
            || reg
                .jobs
                .get(&spec.owner_sid)
                .is_some_and(|e| e.cancelled || e.timeout_fired))
    {
        return false;
    }
    evict_terminal_agent_rows(&mut reg);
    reg.seq += 1;
    let seq = reg.seq;
    reg.jobs.insert(
        spec.id.clone(),
        Entry {
            kind: spec.kind,
            state: spec.state,
            started: Instant::now(),
            finished_elapsed_ms: None,
            name: spec.name,
            notify: spec.notify,
            owner_sid: spec.owner_sid,
            tail: String::new(),
            outcome: None,
            exit_code: None,
            transcript: None,
            timeout_ms: spec.timeout_ms,
            cancel: None,
            steer: None,
            seq,
            claimed: false,
            cancelled: false,
            timeout_fired: false,
        },
    );
    true
}

pub fn transition(id: &str, next: JobState) -> bool {
    let mut reg = lock();
    let Some(entry) = reg.jobs.get_mut(id) else {
        return false;
    };
    if entry.state == next {
        return false;
    }
    if !allowed(entry.state, next) {
        return false;
    }
    entry.state = next;
    if matches!(next, JobState::Done | JobState::Cancelled) {
        entry.finished_elapsed_ms =
            Some(u64::try_from(entry.started.elapsed().as_millis()).unwrap_or(u64::MAX));
    }
    true
}

pub fn get(id: &str) -> Option<JobDetail> {
    let reg = lock();
    reg.jobs.get(id).map(|e| detail_of(id, e))
}

/// Owner-filtered lookup: None on owner mismatch (same filter as list_for_owner).
pub fn get_for_owner(owner_sid: &str, id: &str) -> Option<JobDetail> {
    let reg = lock();
    reg.jobs
        .get(id)
        .filter(|e| e.owner_sid == owner_sid)
        .map(|e| detail_of(id, e))
}

/// Clear the in-memory steer handle; returns whether a row existed.
pub fn clear_steer(id: &str) -> bool {
    let mut reg = lock();
    match reg.jobs.get_mut(id) {
        Some(entry) => {
            entry.steer = None;
            true
        }
        None => false,
    }
}

pub fn list_for_owner(owner_sid: &str) -> Vec<JobRow> {
    let reg = lock();
    let mut entries: Vec<(&String, &Entry)> = reg
        .jobs
        .iter()
        .filter(|(_, e)| e.owner_sid == owner_sid)
        .collect();
    entries.sort_by_key(|(_, e)| e.seq);
    entries.iter().map(|(id, e)| row_of(id, e)).collect()
}

pub fn remove(id: &str) -> bool {
    let mut reg = lock();
    let existed = reg.jobs.remove(id).is_some();
    super::wake::drop_locked(&mut reg, id);
    existed
}

fn with_entry<F: FnOnce(&mut Entry)>(id: &str, f: F) {
    let mut reg = lock();
    if let Some(entry) = reg.jobs.get_mut(id) {
        f(entry);
    }
}

pub fn set_outcome(id: &str, outcome: JobOutcome) {
    with_entry(id, |e| e.outcome = Some(outcome));
}

pub fn set_exit_code(id: &str, code: i32) {
    with_entry(id, |e| e.exit_code = Some(code));
}

pub fn set_transcript(id: &str, path: String) {
    with_entry(id, |e| e.transcript = Some(path));
}

pub fn set_tail(id: &str, tail: String) {
    with_entry(id, |e| e.tail = tail);
}

pub fn set_cancel(id: &str, token: CancellationToken) {
    with_entry(id, |e| e.cancel = Some(token));
}

/// Backfill or clear a row's timeout_ms (no-op on missing row or foreign
/// owner). Continue claims clear the field, so producers re-set it here.
pub fn set_timeout_ms(id: &str, owner_sid: &str, timeout_ms: Option<u64>) {
    let mut reg = lock();
    if let Some(entry) = reg.jobs.get_mut(id).filter(|e| e.owner_sid == owner_sid) {
        entry.timeout_ms = timeout_ms;
    }
}

/// Absolute deadline for a row's timeout (None when unset or row missing).
pub fn deadline_of(id: &str) -> Option<Instant> {
    let reg = lock();
    let entry = reg.jobs.get(id)?;
    let ms = entry
        .timeout_ms
        .filter(|ms| super::types::valid_timeout_ms(*ms))?;
    entry
        .started
        .checked_add(std::time::Duration::from_millis(ms))
}

pub fn cancel_token(id: &str) -> Option<CancellationToken> {
    lock().jobs.get(id).and_then(|e| e.cancel.clone())
}

pub fn set_steer_handle(id: &str, handle: SteerHandle) {
    with_entry(id, |e| e.steer = Some(handle));
}

pub fn steer_handle(id: &str) -> Option<SteerHandle> {
    lock().jobs.get(id).and_then(|e| e.steer.clone())
}

/// Push steer text through the registered handle (called outside the lock).
pub fn push_steer(id: &str, text: String) -> bool {
    let Some(handle) = steer_handle(id) else {
        return false;
    };
    handle(text);
    true
}

pub fn enqueue_completed(done: CompletedAgent) {
    super::wake::push_capped(&mut lock(), done);
}
