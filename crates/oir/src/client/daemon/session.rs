//! Per-session daemon runtime state: running turns and pending
//! steer/queue controls shared across connections.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio_util::sync::CancellationToken;

#[derive(Default)]
pub(super) struct Slot {
    pub(super) run: Option<RunState>,
    pub(super) steer: VecDeque<String>,
    pub(super) queue: VecDeque<String>,
}

pub(super) struct RunState {
    pub(super) id: u64,
    pub(super) token: CancellationToken,
}

/// Outcome of `Sessions::enqueue_control` (single-lock check+push).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ControlPush {
    /// Run is live; text enqueued (steer vec or queue vec).
    Running,
    /// Run is live but this is a queue for a child session (S3):
    /// nothing enqueued, caller must error instead of acking.
    RunningQueueRejected,
    /// No live run; nothing enqueued.
    Idle,
}

/// Per-daemon session control state shared across connections.
#[derive(Default)]
pub(crate) struct Sessions {
    next_id: AtomicU64,
    inner: Mutex<HashMap<String, Slot>>,
    /// Woken on steer/queue enqueues (runner sampling, OIR-179).
    changed: Arc<tokio::sync::Notify>,
    /// Sessions stopped via `stop` whose slot is gone or going;
    /// cleared by the next successful `begin_run_with`. Lock order:
    /// inner -> stopped (never the reverse).
    stopped: Mutex<HashSet<String>>,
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

pub(super) fn pop_locked(slot: &mut Slot, id: u64) -> Option<String> {
    if slot
        .run
        .as_ref()
        .is_none_or(|run| run.id != id || run.token.is_cancelled())
    {
        return None;
    }
    slot.queue.pop_front().or_else(|| slot.steer.pop_front())
}

impl Sessions {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Slot>> {
        self.inner
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn lock_stopped(&self) -> std::sync::MutexGuard<'_, HashSet<String>> {
        self.stopped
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
        self.begin_run_inner(sid, parent, false)
    }

    /// Atomic stopped-check + lease acquisition for the wake
    /// watchdog (S1): the stopped set is consulted and cleared
    /// while the map lock is held (inner -> stopped order), so a
    /// concurrent `stop` cannot slip between the check and the
    /// lease (or be overwritten by one).
    pub(crate) fn begin_run_if_not_stopped(
        self: &Arc<Self>,
        sid: &str,
    ) -> Result<RunLease, String> {
        self.begin_run_inner(sid, &CancellationToken::new(), true)
    }

    fn begin_run_inner(
        self: &Arc<Self>,
        sid: &str,
        parent: &CancellationToken,
        must_not_be_stopped: bool,
    ) -> Result<RunLease, String> {
        let mut map = self.lock();
        if must_not_be_stopped && self.lock_stopped().contains(sid) {
            return Err(format!("session {sid} is stopped"));
        }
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
        // S1: clear stopped under the map lock (inner -> stopped),
        // never after releasing it where a racing stop could be
        // overwritten.
        self.lock_stopped().remove(sid);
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

    pub(crate) fn is_running(&self, sid: &str) -> bool {
        self.lock().get(sid).is_some_and(|slot| slot.run.is_some())
    }

    /// Steer on a running session injects; on an idle session it queues.
    /// Returns whether a turn is currently running. Production
    /// steers go through enqueue_control (N1); kept for tests.
    #[cfg(test)]
    pub(crate) fn steer(&self, sid: &str, text: String) -> bool {
        let running = {
            let mut map = self.lock();
            let slot = map.entry(sid.to_owned()).or_default();
            let running = slot.run.is_some();
            if running {
                slot.steer.push_back(text);
            } else {
                slot.queue.push_back(text);
            }
            running
        };
        self.changed.notify_waiters();
        running
    }

    /// Wakeups for steer/queue enqueues; `enable` before sampling.
    pub(crate) fn changed(&self) -> Arc<tokio::sync::Notify> {
        self.changed.clone()
    }

    pub(crate) fn steer_len(&self, sid: &str) -> usize {
        self.lock().get(sid).map_or(0, |slot| slot.steer.len())
    }

    #[allow(dead_code)]
    pub(crate) fn queue_len(&self, sid: &str) -> usize {
        self.lock().get(sid).map_or(0, |slot| slot.queue.len())
    }

    // Production gating goes through begin_run_if_not_stopped (S1);
    // this remains for tests/diagnostics.
    #[cfg(test)]
    pub(crate) fn is_stopped(&self, sid: &str) -> bool {
        self.lock_stopped().contains(sid)
    }

    /// Single-lock control enqueue (S4): checks the running state
    /// and enqueues under the same lock acquisition, so a run ending
    /// in between can never divert the text into an idle slot (which
    /// would start a detached root turn on a child session). When
    /// queue_ok is false (child session, S3) a queue message on a
    /// running child is rejected without enqueueing.
    pub(crate) fn enqueue_control(
        &self,
        sid: &str,
        text: String,
        steer: bool,
        queue_ok: bool,
    ) -> ControlPush {
        let mut map = self.lock();
        let Some(slot) = map.get_mut(sid) else {
            return ControlPush::Idle;
        };
        if slot.run.is_none() {
            return ControlPush::Idle;
        }
        if steer {
            slot.steer.push_back(text);
        } else if queue_ok {
            slot.queue.push_back(text);
        } else {
            return ControlPush::RunningQueueRejected;
        }
        drop(map);
        self.changed.notify_waiters();
        ControlPush::Running
    }

    /// Enqueue into an idle slot's follow-up queue (detached wake path;
    /// the caller immediately begins the run that consumes it).
    pub(crate) fn queue_idle(&self, sid: &str, text: String) {
        self.lock()
            .entry(sid.to_owned())
            .or_default()
            .queue
            .push_back(text);
        self.changed.notify_waiters();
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
        // S1: mark stopped under the map lock (inner -> stopped).
        self.lock_stopped().insert(sid.to_owned());
        Ok(())
    }

    /// Drains pending steer messages for the turn loop step boundary.
    pub(crate) fn take_steer(&self, sid: &str) -> Vec<String> {
        let mut map = self.lock();
        map.get_mut(sid)
            .map_or_else(Vec::new, |slot| slot.steer.drain(..).collect())
    }

    /// Pops one queued (before steer) message for run `id` without
    /// any finish decision; None when empty or the run is not ours.
    pub(crate) fn pop_next(&self, sid: &str, id: u64) -> Option<String> {
        let mut map = self.lock();
        let slot = map.get_mut(sid)?;
        pop_locked(slot, id)
    }

    /// Pops the next queued/steer message, or atomically ends the run when
    /// there is nothing left to deliver. Production uses
    /// `next_or_finish_if_quiescent` (session_finish); kept for tests.
    #[cfg(test)]
    pub(crate) fn next_or_finish(&self, sid: &str, id: u64) -> Option<String> {
        let mut map = self.lock();
        let slot = map.get_mut(sid)?;
        if let Some(text) = pop_locked(slot, id) {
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
