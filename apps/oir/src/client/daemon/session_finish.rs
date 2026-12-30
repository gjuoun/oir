//! Atomic run-finish paths for Sessions (OIR-179 B5/B6): the
//! quiescent check and the run release happen in one Sessions ->
//! jobs critical section, so a settle or steer landing between a
//! runner's sample and its finish cannot be lost.

use super::session::{Sessions, pop_locked};
use crate::kernel::jobs::WakeCheck;

/// What a finishing runner should do next (`next_or_finish_if_quiescent`).
pub(crate) enum NextStep {
    /// Deliver this queued/steer text as the next turn.
    Text(String),
    /// Nothing left and still quiescent: the run is finished.
    Finish,
    /// A settle arrived after the runner sampled Quiescent: the
    /// run is still ours, loop back and re-sample instead of
    /// finishing (finishing here could strand a PendingWake).
    Retry,
}

impl Sessions {
    /// Pop the next text, or finish the run only if the session is
    /// still quiescent re-checked under the map lock (Sessions ->
    /// jobs order). A settle that landed after the caller's sample
    /// yields `Retry` with the run intact.
    pub(crate) fn next_or_finish_if_quiescent(&self, sid: &str, id: u64) -> NextStep {
        let mut map = self.lock();
        let Some(slot) = map.get_mut(sid) else {
            return NextStep::Finish;
        };
        if let Some(text) = pop_locked(slot, id) {
            return NextStep::Text(text);
        }
        let ours = slot
            .run
            .as_ref()
            .is_some_and(|run| run.id == id && !run.token.is_cancelled());
        if !ours {
            // Logged guard: only clear/remove when the run is still
            // ours by id. A released/superseded slot may carry a new
            // run or that run's queued follow-up; removing it here
            // would delete the other owner's state.
            if slot.run.as_ref().is_some_and(|run| run.id == id) {
                slot.run = None;
                map.remove(sid);
            }
            return NextStep::Finish;
        }
        if !slot.steer.is_empty() || !slot.queue.is_empty() {
            return NextStep::Retry;
        }
        if crate::kernel::jobs::wake_state(sid) != WakeCheck::Quiescent {
            return NextStep::Retry;
        }
        slot.run = None;
        map.remove(sid);
        NextStep::Finish
    }

    /// Release run `id` only if it is still ours, no steer text
    /// is pending, and the session is quiescent — all checked
    /// under the map lock (Sessions -> jobs). Used by subagent
    /// lease exit so a steer landing after the executor's sample
    /// is not cleared by the lease drop (B5). Returns true when
    /// dropping the lease is safe (already released, or released
    /// here); false means the runner must loop instead of exiting.
    /// N1: queue text is deliberately NOT checked — this lease is
    /// subagent-only and never drains slot.queue, so queue text
    /// (root/idle path) must not block child exit; checking it
    /// turned any orphaned queue entry into a permanent busy loop.
    pub(crate) fn release_if_quiescent(&self, sid: &str, id: u64) -> bool {
        let mut map = self.lock();
        let Some(slot) = map.get_mut(sid) else {
            return true;
        };
        match &slot.run {
            Some(run) if run.id == id => {}
            _ => return true,
        }
        if !slot.steer.is_empty() {
            return false;
        }
        if crate::kernel::jobs::wake_state(sid) != WakeCheck::Quiescent {
            return false;
        }
        slot.run = None;
        map.remove(sid);
        true
    }
}
