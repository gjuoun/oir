use std::sync::{PoisonError, Weak};
use std::time::Instant;

use super::batch::Inner;

/// Background flusher: waits on the condvar until the earliest dynamic
/// deadline, then writes all pending events in one SQLite transaction.
pub(super) fn flusher_loop(weak: &Weak<Inner>) {
    let Some(inner) = weak.upgrade() else {
        return;
    };
    let mut state = inner.state.lock().unwrap_or_else(PoisonError::into_inner);
    loop {
        if state.stop {
            return;
        }
        if state.pending.is_empty() {
            state.deadline = None;
            state = inner.cv.wait(state).unwrap_or_else(PoisonError::into_inner);
            continue;
        }
        let deadline = state.deadline.unwrap_or_else(Instant::now);
        let now = Instant::now();
        if now >= deadline {
            if state.flush_locked().is_err() {
                // Sticky error: keep pending, wait for notify/shutdown.
                state = inner.cv.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
            continue;
        }
        let wait = deadline.saturating_duration_since(now);
        let (guard, _timeout) = inner
            .cv
            .wait_timeout(state, wait)
            .unwrap_or_else(PoisonError::into_inner);
        state = guard;
    }
}
