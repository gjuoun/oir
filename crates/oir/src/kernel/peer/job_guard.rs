//! Peer turn freeze decision + abnormal settle guard (split for the
//! 300-line gate).

use serde_json::{Value, json};

use super::job::{
    CompletedPeer, lock_registry, mirror_cancelled, push_completed, transcript_path_for,
};
use super::job_report::notify_completion;

pub(super) fn zero_usage() -> Value {
    json!({ "input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0, "external": true })
}

pub(super) enum Frozen {
    Next(String),
    Term { timed_out: bool, save_session: bool },
}

/// Settles the job as an error if the turn task panics or is aborted
/// before its normal end, so a running slot can never leak silently.
pub(super) struct SettleGuard {
    pub(super) job_id: String,
    pub(super) peer: String,
    pub(super) name: String,
    pub(super) parent_sid: String,
    pub(super) armed: bool,
}

impl Drop for SettleGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let old_watcher;
        let mut reg = lock_registry();
        let wake = !crate::kernel::jobs::owner_stopped(&self.parent_sid);
        push_completed(
            &mut reg,
            CompletedPeer {
                parent_sid: self.parent_sid.clone(),
                job_id: self.job_id.clone(),
                peer: self.peer.clone(),
                status: "error".to_owned(),
                name: self.name.clone(),
                outcome: crate::kernel::jobs::JobOutcome::Error,
                report: "peer turn task ended unexpectedly".to_owned(),
                transcript_path: transcript_path_for(&self.job_id)
                    .to_string_lossy()
                    .into_owned(),
                usage: zero_usage(),
                wake,
            },
        );
        old_watcher = if let Some(entry) = reg.jobs.get_mut(&self.job_id) {
            if let Some(token) = entry.cancel.take() {
                token.cancel();
            }
            entry.queue.clear();
            entry.steer = None;
            entry.running = false;
            entry.settling = false;
            entry.watcher_done.take()
        } else {
            None
        };
        mirror_cancelled(&self.job_id, crate::kernel::jobs::JobOutcome::Error);
        drop(reg);
        if let Some(watcher) = old_watcher {
            watcher.cancel();
        }
        crate::kernel::jobs::notify_completion();
        notify_completion();
    }
}
