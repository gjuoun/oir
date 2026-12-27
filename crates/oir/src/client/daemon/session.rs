//! Per-session daemon runtime state: running turns and pending
//! steer/queue controls shared across connections.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

#[derive(Default)]
struct Slot {
    run: Option<RunState>,
    steer: VecDeque<String>,
    queue: VecDeque<String>,
}

struct RunState {
    id: u64,
    token: CancellationToken,
}

/// Per-daemon session control state shared across connections.
#[derive(Default)]
pub(crate) struct Sessions {
    next_id: AtomicU64,
    inner: Mutex<HashMap<String, Slot>>,
}

/// Lease for one session run (a connection loop or detached control run).
/// Dropping it clears the running state if this lease still owns it.
pub(crate) struct RunLease {
    sessions: Arc<Sessions>,
    sid: String,
    pub(crate) id: u64,
    pub(crate) token: CancellationToken,
}

impl Drop for RunLease {
    fn drop(&mut self) {
        self.token.cancel();
        self.sessions.finish_run(&self.sid, self.id);
    }
}

impl Sessions {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn begin_run(self: &Arc<Self>, sid: &str) -> Result<RunLease, String> {
        self.begin_run_with(sid, &CancellationToken::new())
    }

    /// Like `begin_run`, but the run token is a child of `parent` so
    /// cancelling the parent is visible synchronously through
    /// `lease.token.is_cancelled()` (no propagation task needed).
    pub(crate) fn begin_run_with(
        self: &Arc<Self>,
        sid: &str,
        parent: &CancellationToken,
    ) -> Result<RunLease, String> {
        let mut map = self.lock();
        let slot = map.entry(sid.to_owned()).or_default();
        if slot.run.is_some() {
            return Err(format!("session {sid} is already running"));
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst) + 1;
        let token = parent.child_token();
        slot.run = Some(RunState {
            id,
            token: token.clone(),
        });
        Ok(RunLease {
            sessions: Arc::clone(self),
            sid: sid.to_owned(),
            id,
            token,
        })
    }

    fn finish_run(&self, sid: &str, id: u64) {
        let mut map = self.lock();
        if let Some(slot) = map.get_mut(sid) {
            if slot.run.as_ref().is_some_and(|run| run.id == id) {
                // The run owned by this lease is over: any pending
                // steer/queue text belongs to it and is dropped, so a
                // slot can never outlive its run.
                slot.run = None;
                slot.steer.clear();
                slot.queue.clear();
            }
            if slot.run.is_none() && slot.steer.is_empty() && slot.queue.is_empty() {
                map.remove(sid);
            }
        }
    }

    /// Atomically steer a running session; false (and no state change)
    /// when no run is active. Closes the check-then-steer race.
    pub(crate) fn steer_if_running(&self, sid: &str, text: String) -> bool {
        let mut map = self.lock();
        let Some(slot) = map.get_mut(sid) else {
            return false;
        };
        // A run whose token is already cancelled will drop its slot
        // state in finish_run: report false so the caller falls back to
        // its own queue instead of losing the text.
        if slot.run.as_ref().is_none_or(|run| run.token.is_cancelled()) {
            return false;
        }
        slot.steer.push_back(text);
        true
    }

    pub(crate) fn is_running(&self, sid: &str) -> bool {
        self.lock().get(sid).is_some_and(|slot| slot.run.is_some())
    }

    /// Steer on a running session injects; on an idle session it queues.
    /// Returns whether a turn is currently running.
    pub(crate) fn steer(&self, sid: &str, text: String) -> bool {
        let mut map = self.lock();
        let slot = map.entry(sid.to_owned()).or_default();
        let running = slot.run.is_some();
        if running {
            slot.steer.push_back(text);
        } else {
            slot.queue.push_back(text);
        }
        running
    }

    /// Queue always enqueues; returns whether a turn is already running.
    pub(crate) fn queue(&self, sid: &str, text: String) -> bool {
        let mut map = self.lock();
        let slot = map.entry(sid.to_owned()).or_default();
        let running = slot.run.is_some();
        slot.queue.push_back(text);
        running
    }

    pub(crate) fn stop(&self, sid: &str) -> Result<(), String> {
        let mut map = self.lock();
        let Some(slot) = map.get_mut(sid) else {
            return Err(format!("session {sid} is not running"));
        };
        let Some(run) = slot.run.as_ref() else {
            return Err(format!("session {sid} is not running"));
        };
        run.token.cancel();
        slot.steer.clear();
        slot.queue.clear();
        Ok(())
    }

    /// Drains pending steer messages for the turn loop step boundary.
    pub(crate) fn take_steer(&self, sid: &str) -> Vec<String> {
        let mut map = self.lock();
        map.get_mut(sid)
            .map_or_else(Vec::new, |slot| slot.steer.drain(..).collect())
    }

    /// Pops the next queued/steer message, or atomically ends the run when
    /// there is nothing left to deliver.
    pub(crate) fn next_or_finish(&self, sid: &str, id: u64) -> Option<String> {
        let mut map = self.lock();
        let slot = map.get_mut(sid)?;
        if slot
            .run
            .as_ref()
            .is_none_or(|run| run.id != id || run.token.is_cancelled())
        {
            return None;
        }
        if let Some(text) = slot.queue.pop_front().or_else(|| slot.steer.pop_front()) {
            return Some(text);
        }
        slot.run = None;
        map.remove(sid);
        None
    }
}

#[cfg(test)]
#[path = "tests/session.rs"]
mod tests;
