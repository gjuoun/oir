//! Peer completion bookkeeping: finished-turn queue, step-boundary
//! peer_report injection, and the completion wake-up notify.

use std::sync::OnceLock;

use serde_json::json;

use super::job::{CompletedPeer, KIND_REPORT, lock_registry};
use crate::kernel::store::{AppendOptions, Store, StoreError};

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
    taken
}

/// Append peer_report events for all completed turns of a parent
/// session. Returns true when at least one was injected. Event rows
/// carry zero tokens: peer usage lives in the payload as external.
pub fn inject_completed_peer(store: &Store, parent_sid: &str) -> Result<bool, StoreError> {
    let done = take_completed(parent_sid);
    if done.is_empty() {
        return Ok(false);
    }
    let mut store = store.clone();
    for peer in done {
        let payload = json!({
            "job_id": peer.job_id,
            "peer": peer.peer,
            "status": peer.status,
            "report": peer.report,
            "transcript_path": peer.transcript_path,
            "usage": peer.usage,
            "external": true,
        });
        store.append(
            parent_sid,
            KIND_REPORT,
            &payload.to_string(),
            AppendOptions {
                tainted: true,
                ..AppendOptions::default()
            },
        )?;
    }
    Ok(true)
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
