//! Peer job turn loop: runs one background peer turn at a time and
//! hands the session back to the registry when idle.

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::job::{
    CompletedPeer, lock_registry, mirror_cancelled, mirror_registered, mirror_settled,
    peer_outcome, push_completed, transcript_path_for,
};
use super::job_ops::{append_peer_events, append_turn_record};
use super::job_report::notify_completion;
use super::session::PeerSession;
use crate::kernel::store::Store;

fn zero_usage() -> Value {
    json!({ "input_tokens": 0, "output_tokens": 0, "cache_read_tokens": 0, "cache_write_tokens": 0, "external": true })
}

/// Settles the job as an error if the turn task panics or is aborted
/// before its normal end, so a running slot can never leak silently.
struct SettleGuard {
    job_id: String,
    peer: String,
    name: String,
    parent_sid: String,
    armed: bool,
}

impl Drop for SettleGuard {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut reg = lock_registry();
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
                wake: true,
            },
        );
        if let Some(entry) = reg.jobs.get_mut(&self.job_id) {
            // Cancel the abandoned turn too: its turn task runs
            // detached and would otherwise keep going.
            if let Some(token) = entry.cancel.take() {
                token.cancel();
            }
            entry.queue.clear();
            entry.steer = None;
            entry.running = false;
        }
        // S2: mirror the terminal row under the peer lock, then
        // notify both waiters after releasing it.
        mirror_cancelled(&self.job_id, crate::kernel::jobs::JobOutcome::Error);
        drop(reg);
        crate::kernel::jobs::notify_completion();
        notify_completion();
    }
}

/// Spawn the detached turn loop for one peer job.
#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_turn(
    store: Store,
    job_id: String,
    peer: String,
    name: String,
    parent_sid: String,
    session: PeerSession,
    first_task: String,
    first_cancel: CancellationToken,
) {
    mirror_registered(&job_id, &parent_sid, &name);
    tokio::spawn(async move {
        run_turns(
            store,
            job_id,
            peer,
            name,
            parent_sid,
            session,
            first_task,
            first_cancel,
        )
        .await;
    });
}

#[allow(clippy::too_many_arguments)]
async fn run_turns(
    store: Store,
    job_id: String,
    peer: String,
    name: String,
    parent_sid: String,
    session: PeerSession,
    first_task: String,
    first_cancel: CancellationToken,
) {
    let mut guard = SettleGuard {
        job_id: job_id.clone(),
        peer: peer.clone(),
        name: name.clone(),
        parent_sid: parent_sid.clone(),
        armed: true,
    };
    let mut session_opt = Some(session);
    let mut first_cancel = Some(first_cancel);
    let mut task = first_task;
    loop {
        let Some(mut session) = session_opt.take() else {
            break;
        };
        // Take the turn's cancel token under the registry lock and check
        // the shutdown generation in the same critical section. The next
        // token is pre-registered when the previous turn queues it, so
        // entry.cancel stays Some for the whole running lifetime and a
        // peer_kill landing between turns still cancels the next one.
        let mut stale = false;
        let cancel = {
            let mut reg = lock_registry();
            let generation = reg.generation;
            match reg.jobs.get_mut(&job_id) {
                Some(entry) if entry.generation == generation => {
                    if entry.cancel.is_none() {
                        entry.cancel = Some(first_cancel.take().unwrap_or_default());
                    }
                    entry.cancel.clone().unwrap_or_default()
                }
                Some(entry) => {
                    entry.running = false;
                    entry.cancel = None;
                    entry.queue.clear();
                    entry.steer = None;
                    stale = true;
                    CancellationToken::new()
                }
                None => {
                    stale = true;
                    CancellationToken::new()
                }
            }
        };
        if stale {
            // Shutdown (or eviction) raced the queue pop: drop the
            // session (kills a live child) instead of respawning, and
            // wake turn-end waiters now that running is cleared.
            drop(session);
            mirror_cancelled(&job_id, crate::kernel::jobs::JobOutcome::Killed);
            crate::kernel::jobs::notify_completion();
            notify_completion();
            break;
        }
        let outcome = session.prompt_task(&task, &cancel).await;
        let (status, report, usage, updates) = match outcome {
            Ok(out) => (out.status, out.report, out.usage, out.updates),
            Err(e) => ("error".to_owned(), e, zero_usage(), Vec::new()),
        };
        append_peer_events(&store, &job_id, &updates);
        append_turn_record(&store, &job_id, &peer, &status, &report, &usage, &task);
        let outcome = peer_outcome(&status);
        let mirror_status = status.clone();
        let mut reg = lock_registry();
        push_completed(
            &mut reg,
            CompletedPeer {
                parent_sid: parent_sid.clone(),
                job_id: job_id.clone(),
                peer: peer.clone(),
                status,
                name: name.clone(),
                outcome,
                report,
                transcript_path: transcript_path_for(&job_id).to_string_lossy().into_owned(),
                usage,
                wake: true,
            },
        );
        let generation = reg.generation;
        let next = reg.jobs.get_mut(&job_id).and_then(|entry| {
            if entry.generation != generation {
                entry.cancel = None;
                entry.running = false;
                entry.queue.clear();
                entry.steer = None;
                None
            } else if entry.queue.is_empty() {
                entry.cancel = None;
                entry.steer = None;
                entry.session = Some(session);
                entry.running = false;
                None
            } else {
                // Pre-register the next turn's cancel token inside this
                // lock: entry.running stays true and entry.cancel stays
                // Some across the inter-turn boundary.
                let next_cancel = CancellationToken::new();
                entry.cancel = Some(next_cancel.clone());
                first_cancel = Some(next_cancel);
                session_opt = Some(session);
                Some(entry.queue.remove(0))
            }
        });
        // S2: final round mirrors to its terminal row under the
        // peer lock (peer -> jobs) before either notify, so a
        // parent runner sampling on the wake already sees the
        // terminal row, and a concurrent continue cannot race a
        // late mirror. Intermediate rounds already recorded their
        // pending wake in push_completed under this same lock.
        if next.is_none() {
            mirror_settled(&job_id, &mirror_status);
        }
        drop(reg);
        crate::kernel::jobs::notify_completion();
        notify_completion();
        match next {
            Some(next_task) => {
                task = next_task;
            }
            None => break,
        }
    }
    guard.armed = false;
}
