//! Atomic timeout/cancel claims and the stopped-owner gate (OIR-180 fix1).

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use tokio_util::sync::CancellationToken;

use super::registry::{is_live, lock};
use super::types::{JobKind, valid_timeout_ms};

/// Mark a live row cancelled by an external kill/stop (atomic with clearing
/// steer). Returns its token so the caller cancels it outside the jobs lock.
pub fn mark_cancelled(id: &str) -> Option<CancellationToken> {
    let mut reg = lock();
    let entry = reg.jobs.get_mut(id)?;
    if !is_live(entry.state) || entry.timeout_fired {
        return None;
    }
    entry.cancelled = true;
    entry.steer = None;
    entry.cancel.clone()
}

/// Atomically claim a live row's timeout: owner/kind/deadline must match,
/// no external cancel and no prior timeout. Sets the timeout flag and
/// clears steer under the same lock.
pub fn claim_timeout(
    id: &str,
    owner_sid: &str,
    deadline: Instant,
    timed_out: &std::sync::atomic::AtomicBool,
) -> bool {
    let mut reg = lock();
    let Some(entry) = reg.jobs.get_mut(id) else {
        return false;
    };
    if entry.owner_sid != owner_sid
        || !matches!(entry.kind, JobKind::Agent)
        || !is_live(entry.state)
        || entry.cancelled
        || entry.timeout_fired
        || entry
            .cancel
            .as_ref()
            .is_some_and(CancellationToken::is_cancelled)
    {
        return false;
    }
    let Some(ms) = entry.timeout_ms.filter(|ms| valid_timeout_ms(*ms)) else {
        return false;
    };
    if entry
        .started
        .checked_add(std::time::Duration::from_millis(ms))
        != Some(deadline)
    {
        return false;
    }
    entry.timeout_fired = true;
    entry.steer = None;
    timed_out.store(true, std::sync::atomic::Ordering::SeqCst);
    true
}

fn stopped_owners() -> &'static Mutex<HashSet<String>> {
    static STOPPED: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    STOPPED.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn mark_owner_stopped(sid: &str) {
    stopped_owners()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .insert(sid.to_owned());
}

pub fn clear_owner_stopped(sid: &str) {
    stopped_owners()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .remove(sid);
}

pub fn owner_stopped(sid: &str) -> bool {
    stopped_owners()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .contains(sid)
}
