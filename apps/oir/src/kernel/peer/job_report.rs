//! Peer completion bookkeeping: finished-turn queue, step-boundary
//! peer_report injection, and the completion wake-up notify.

use std::sync::OnceLock;

use serde_json::json;

use super::job::{CompletedPeer, lock_registry};
use crate::kernel::store::{AppendOptions, Store, StoreError};

/// What a waiting parent turn should do, sampled under one registry
/// lock so a settle landing mid-check cannot be missed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeerWait {
    /// A completed report is ready to inject.
    Ready,
    /// At least one peer job is still running.
    Running,
    /// Nothing running and nothing to inject.
    Idle,
}

/// Take finished peer turns for one parent session (step-boundary
/// injection source).
#[must_use]
pub fn take_completed(parent_sid: &str) -> Vec<CompletedPeer> {
    let mut reg = lock_registry();
    let mut taken = Vec::new();
    let mut keep = Vec::new();
    for done in reg.completed.drain(..) {
        if done.parent_sid == parent_sid {
            taken.push(done);
        } else {
            keep.push(done);
        }
    }
    reg.completed = keep;
    for done in &taken {
        if done.wake {
            crate::kernel::jobs::note_wake_taken(&done.job_id);
        }
    }
    taken
}

/// Append peer_report events for all completed turns of a parent
/// session. Returns true when at least one was injected. Event rows
/// carry zero tokens: peer usage lives in the payload as external.
/// On a store error the failed report and everything after it go back
/// to the front of the queue for a later retry.
pub fn inject_completed_peer(store: &Store, parent_sid: &str) -> Result<bool, StoreError> {
    let done = take_completed(parent_sid);
    if done.is_empty() {
        return Ok(false);
    }
    let mut store = store.clone();
    let mut iter = done.into_iter();
    while let Some(peer) = iter.next() {
        let CompletedPeer {
            parent_sid,
            job_id,
            peer: peer_name,
            status,
            name,
            outcome,
            report,
            transcript_path,
            usage,
            wake,
        } = peer;
        let text = crate::kernel::jobs::result_text(
            crate::kernel::jobs::JobKind::Peer,
            &job_id,
            &name,
            outcome,
            &report,
        );
        let payload = json!({
            "text": text,
            "source": "harness",
            "job_id": job_id,
            "name": name,
            "outcome": crate::kernel::jobs::outcome_str(outcome),
            "path": transcript_path,
            "usage": usage,
        });
        let job_ref = store
            .get_session(&job_id)
            .ok()
            .flatten()
            .and_then(|s| s.spawn_event);
        let result = store.append(
            &parent_sid,
            crate::kernel::types::kind::CONTEXT,
            &payload.to_string(),
            AppendOptions {
                tainted: true,
                job_ref,
                job_status: Some(peer_job_status(&status).to_owned()),
                ..AppendOptions::default()
            },
        );
        if let Err(e) = result {
            let mut rest = vec![CompletedPeer {
                parent_sid: parent_sid.clone(),
                job_id: job_id.clone(),
                peer: peer_name,
                status,
                name,
                outcome,
                report,
                transcript_path,
                usage,
                wake,
            }];
            rest.extend(iter);
            // B2: re-note every wake item (including repeated
            // job_ids from earlier steered rounds) while holding
            // the peer lock, before the queue is visible again.
            let mut reg = lock_registry();
            for done in &rest {
                if done.wake {
                    crate::kernel::jobs::note_pending_wake(&done.job_id, &done.parent_sid, true);
                }
            }
            for done in rest.into_iter().rev() {
                reg.completed.insert(0, done);
            }
            return Err(e);
        }
    }
    Ok(true)
}

/// Normalizes a peer completion status into the jobs-projection
/// terminal vocabulary: raw peer statuses (completed, end_turn)
/// would never be terminal, so they map to done here.
fn peer_job_status(status: &str) -> &'static str {
    match status {
        "completed" | "end_turn" | "" => "done",
        "cancelled" => "cancelled",
        "timeout" => "timeout",
        "killed" => "killed",
        _ => "error",
    }
}

fn completion_notify() -> &'static tokio::sync::Notify {
    static NOTIFY: OnceLock<tokio::sync::Notify> = OnceLock::new();
    NOTIFY.get_or_init(tokio::sync::Notify::new)
}

/// Wake every waiter of `completion_notified` after a peer turn settled.
pub(super) fn notify_completion() {
    completion_notify().notify_waiters();
}

/// Notified when any peer turn settles; call `enable` before awaiting.
pub fn completion_notified() -> tokio::sync::futures::Notified<'static> {
    completion_notify().notified()
}

/// Sample both "has a completed report" and "has a running job" under
/// one registry lock (a settle between two separate locks would look
/// idle while a report is queued).
#[must_use]
pub fn peer_wait_state(parent_sid: &str) -> PeerWait {
    let reg = lock_registry();
    if reg.completed.iter().any(|c| c.parent_sid == parent_sid) {
        return PeerWait::Ready;
    }
    if reg
        .jobs
        .values()
        .any(|e| e.running && e.parent_sid == parent_sid)
    {
        return PeerWait::Running;
    }
    PeerWait::Idle
}

/// True when any peer job of `parent_sid` is still running.
#[must_use]
pub fn has_running_for(parent_sid: &str) -> bool {
    lock_registry()
        .jobs
        .values()
        .any(|e| e.running && e.parent_sid == parent_sid)
}

/// True when a completed peer turn for `parent_sid` awaits injection.
#[must_use]
pub fn has_completed_for(parent_sid: &str) -> bool {
    lock_registry()
        .completed
        .iter()
        .any(|c| c.parent_sid == parent_sid)
}
