use std::collections::{HashMap, VecDeque};
use std::sync::{Mutex, OnceLock};

const WINDOW: usize = 10;
const CONSECUTIVE_POLLS: usize = 3;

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

/// Records one tool call for `sid`: `is_poll` is true only for process
/// `status`/`list`; keeps the last 10 calls in order.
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

/// True when the last 3 recorded tool calls of `sid` are all poll calls.
pub fn poll_limit_hit(sid: &str) -> bool {
    poll_windows()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(sid)
        .is_some_and(|window| {
            window.len() >= CONSECUTIVE_POLLS
                && window
                    .iter()
                    .rev()
                    .take(CONSECUTIVE_POLLS)
                    .all(|&is_poll| is_poll)
        })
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
