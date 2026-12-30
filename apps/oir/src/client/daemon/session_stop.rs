//! Session stop (OIR-180 Step 8 + fix1/fix2): success also when only live
//! jobs remain, mark stopped under the map lock, then cascade-kill owned jobs.

use super::session::Sessions;

impl Sessions {
    pub(crate) fn mark_stopped(&self, sid: &str) {
        let mut map = self.lock();
        if let Some(slot) = map.get_mut(sid) {
            if let Some(run) = slot.run.as_ref() {
                run.token.cancel();
            }
            slot.steer.clear();
            slot.queue.clear();
        }
        self.lock_stopped().insert(sid.to_owned());
        crate::kernel::jobs::mark_owner_stopped(sid);
    }

    pub(crate) fn stop(&self, sid: &str) -> Result<(), String> {
        let live_job = crate::kernel::jobs::has_live_job(sid);
        let job_token;
        {
            let mut map = self.lock();
            let slot = map.get_mut(sid);
            let has_run = slot.as_ref().is_some_and(|s| s.run.is_some());
            if !has_run && !live_job {
                return Err(format!("session {sid} is not running"));
            }
            // S1: mark the child job row cancelled under the jobs lock
            // before cancelling the lease/run token so a timeout watcher
            // cannot overwrite an external stop.
            job_token = crate::kernel::jobs::mark_cancelled(sid);
            if let Some(slot) = slot {
                slot.steer.clear();
                slot.queue.clear();
                if let Some(run) = slot.run.as_ref() {
                    run.token.cancel();
                }
            }
            // S1: mark stopped under the map lock (inner -> stopped ->
            // jobs::STOPPED), racing begin_run clears cannot poison a new run.
            self.lock_stopped().insert(sid.to_owned());
            crate::kernel::jobs::mark_owner_stopped(sid);
        }
        let child_job = job_token.is_some();
        if let Some(token) = job_token {
            token.cancel();
        }
        // L1: a stopped child session tears down silently; a root stop keeps
        // killed bash results pending for a later turn.
        if child_job {
            crate::kernel::jobs::kill_owned_silent(sid, crate::kernel::jobs::JobOutcome::Killed);
        } else {
            crate::kernel::jobs::kill_owned_recursive(sid, crate::kernel::jobs::JobOutcome::Killed);
        }
        Ok(())
    }
}
