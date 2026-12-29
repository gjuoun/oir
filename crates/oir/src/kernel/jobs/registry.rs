use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use tokio_util::sync::CancellationToken;

pub use super::types::{
    CompletedAgent, JobDetail, JobKind, JobOutcome, JobRow, JobSpec, JobState, SteerHandle,
    WaitState,
};
struct Entry {
    kind: JobKind,
    state: JobState,
    started: Instant,
    finished_elapsed_ms: Option<u64>,
    name: String,
    notify: bool,
    owner_sid: String,
    tail: String,
    outcome: Option<JobOutcome>,
    exit_code: Option<i32>,
    transcript: Option<String>,
    cancel: Option<CancellationToken>,
    steer: Option<SteerHandle>,
    seq: u64,
}

#[derive(Default)]
struct Registry {
    jobs: HashMap<String, Entry>,
    completed: Vec<CompletedAgent>,
    seq: u64,
}

fn registry() -> &'static Mutex<Registry> {
    static REGISTRY: OnceLock<Mutex<Registry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(Registry::default()))
}

fn lock() -> std::sync::MutexGuard<'static, Registry> {
    registry()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn allowed(from: JobState, to: JobState) -> bool {
    use JobState::{Cancelled, Done, Queued, Running};
    matches!(
        (from, to),
        (Queued, Running | Cancelled) | (Running, Done | Cancelled)
    )
}

fn elapsed(entry: &Entry) -> u64 {
    entry
        .finished_elapsed_ms
        .unwrap_or_else(|| u64::try_from(entry.started.elapsed().as_millis()).unwrap_or(u64::MAX))
}

fn row_of(id: &str, entry: &Entry) -> JobRow {
    JobRow {
        id: id.to_owned(),
        kind: entry.kind,
        state: entry.state,
        elapsed_ms: elapsed(entry),
        name: entry.name.clone(),
        notify: entry.notify,
        owner_sid: entry.owner_sid.clone(),
    }
}

fn detail_of(id: &str, entry: &Entry) -> JobDetail {
    JobDetail {
        id: id.to_owned(),
        kind: entry.kind,
        state: entry.state,
        elapsed_ms: elapsed(entry),
        name: entry.name.clone(),
        notify: entry.notify,
        owner_sid: entry.owner_sid.clone(),
        tail: entry.tail.clone(),
        outcome: entry.outcome,
        exit_code: entry.exit_code,
        transcript: entry.transcript.clone(),
    }
}

pub fn register(spec: JobSpec) {
    let mut reg = lock();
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
            cancel: None,
            steer: None,
            seq,
        },
    );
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
    lock().jobs.remove(id).is_some()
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
    lock().completed.push(done);
}

/// Take all finished agent reports for one parent (each taken once).
pub fn take_completed(owner_sid: &str) -> Vec<CompletedAgent> {
    let mut reg = lock();
    let mut taken = Vec::new();
    let mut keep = Vec::new();
    for done in reg.completed.drain(..) {
        if done.parent_sid == owner_sid {
            taken.push(done);
        } else {
            keep.push(done);
        }
    }
    reg.completed = keep;
    taken
}

/// One-lock snapshot: a settle landing mid-check cannot be missed when the
/// caller enabled the notify first.
pub fn wait_state(owner_sid: &str, kind: JobKind) -> WaitState {
    let reg = lock();
    if kind == JobKind::Agent && reg.completed.iter().any(|c| c.parent_sid == owner_sid) {
        return WaitState::Ready;
    }
    let running = reg.jobs.values().any(|e| {
        e.owner_sid == owner_sid
            && e.kind == kind
            && e.notify
            && matches!(e.state, JobState::Queued | JobState::Running)
    });
    if running {
        WaitState::Running
    } else {
        WaitState::Idle
    }
}

fn completion_notify() -> &'static tokio::sync::Notify {
    static NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Wake every waiter after a registry settle or completed-report enqueue.
pub fn notify_completion() {
    completion_notify().notify_waiters();
}

/// Notified on any registry settle; enable before awaiting (no permit stored).
pub fn completion_notified() -> tokio::sync::futures::Notified<'static> {
    completion_notify().notified()
}
