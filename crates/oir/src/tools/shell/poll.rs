use serde_json::Value;

use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

const WINDOW: usize = 10;
const POLLS_IN_WINDOW: usize = 5;

pub const POLL_LIMIT_TEXT: &str = "poll limit reached (5 job queries in the last 10 tool calls) — end your turn; the completion arrives as a <bash-result job-id=\"…\"> message";

/// Shared poll gate for job query handlers: rejects when a live notify
/// job exists and the window already holds 4 polls (so this call would
/// be the 5th); records this call either way. Returns true if rejected.
pub fn poll_gate(sid: &str) -> bool {
    let rejected = has_live_notify_job(sid) && poll_count(sid) >= POLLS_IN_WINDOW - 1;
    record_tool_call(sid, true);
    rejected
}

/// True for job query calls: job_list/job_status, and process by action
/// (list/status). job_kill and every other tool are never queries.
pub fn is_job_query(name: &str, input: &Value) -> bool {
    match name {
        "job_list" | "job_status" => true,
        "process" => matches!(
            input.get("action").and_then(Value::as_str),
            Some("list" | "status")
        ),
        _ => false,
    }
}

/// Names whose handlers record poll accounting themselves; ordinary
/// dispatch must not record them a second time.
pub fn is_job_tool_name(name: &str) -> bool {
    matches!(name, "process" | "job_list" | "job_status" | "job_kill")
}

/// True when the owner has a live (queued/running) notify job of any kind.
pub fn has_live_notify_job(owner_sid: &str) -> bool {
    use crate::kernel::jobs::{JobKind, has_live_notify};
    [JobKind::Bash, JobKind::Agent, JobKind::Peer]
        .iter()
        .any(|kind| has_live_notify(owner_sid, *kind))
}

fn poll_windows() -> &'static Mutex<HashMap<String, VecDeque<bool>>> {
    static WINDOWS: OnceLock<Mutex<HashMap<String, VecDeque<bool>>>> = OnceLock::new();
    WINDOWS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Clears the sliding poll window for `sid` (turn start and after a
/// `<bash-result>` completion is injected).
pub fn reset_poll_count(sid: &str) {
    poll_windows()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(sid);
}

/// Records one tool call for `sid`; keeps the last 10 calls in order.
pub fn record_tool_call(sid: &str, is_poll: bool) {
    let mut windows = poll_windows()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let window = windows.entry(sid.to_owned()).or_default();
    if window.len() == WINDOW {
        window.pop_front();
    }
    window.push_back(is_poll);
}

/// Number of poll calls currently in the sliding window for `sid`.
pub fn poll_count(sid: &str) -> usize {
    poll_windows()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(sid)
        .map_or(0, |window| window.iter().filter(|&&p| p).count())
}

/// True when the window holds at least 5 polls (5-in-10 rule).
pub fn poll_limit_hit(sid: &str) -> bool {
    poll_count(sid) >= POLLS_IN_WINDOW
}

#[cfg(test)]
pub(super) fn window_snapshot(sid: &str) -> Vec<bool> {
    let windows = poll_windows()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    match windows.get(sid) {
        Some(window) => window.iter().copied().collect(),
        None => Vec::new(),
    }
}
