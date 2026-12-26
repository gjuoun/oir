use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

const MAX_POLLS_PER_TURN: u32 = 3;

fn poll_counts() -> &'static Mutex<HashMap<String, u32>> {
    static COUNTS: OnceLock<Mutex<HashMap<String, u32>>> = OnceLock::new();
    COUNTS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Clears the per-turn process status/list poll counter for `sid`.
pub fn reset_poll_count(sid: &str) {
    poll_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(sid);
}

/// Counts one process status/list call for `sid`; true once the per-turn
/// limit (3) is exceeded.
pub(super) fn poll_count_bump(sid: &str) -> bool {
    let mut counts = poll_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let count = counts.entry(sid.to_owned()).or_insert(0);
    *count += 1;
    *count > MAX_POLLS_PER_TURN
}

/// True when the session has already exceeded the per-turn poll limit.
pub fn poll_limit_hit(sid: &str) -> bool {
    poll_counts()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .get(sid)
        .is_some_and(|&count| count > MAX_POLLS_PER_TURN)
}
