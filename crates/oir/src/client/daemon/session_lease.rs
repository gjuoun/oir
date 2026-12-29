//! Daemon SessionLease adapter (split from session.rs for the
//! 300-line gate, OIR-179 Step 4): wraps a run lease so child
//! turns read steer from the session slot and can peek its length.

use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use super::session::{RunLease, Sessions};
use crate::kernel::turn::{SessionLease, SessionRunFactory, SteerQueue};

/// Lease guard wrapping a daemon run lease: session show reads the
/// slot, session steer/queue feed the child steer source, and the
/// lease token is the child turn cancel (session stop cancels it).
struct DaemonLease {
    lease: RunLease,
    sessions: Arc<Sessions>,
    sid: String,
}

impl SessionLease for DaemonLease {
    fn token(&self) -> CancellationToken {
        self.lease.token.clone()
    }

    fn steer_source(&self) -> SteerQueue {
        let sessions = self.sessions.clone();
        let sid = self.sid.clone();
        let peek_sessions = self.sessions.clone();
        let peek_sid = self.sid.clone();
        SteerQueue::new_with_peek_changed(
            move || sessions.take_steer(&sid),
            move || peek_sessions.steer_len(&peek_sid),
            self.sessions.changed(),
        )
    }

    fn steer_changed(&self) -> Option<Arc<tokio::sync::Notify>> {
        Some(self.sessions.changed())
    }

    fn release_if_idle(&self) -> bool {
        self.sessions.release_if_quiescent(&self.sid, self.lease.id)
    }

    fn push_steer(&self, text: String) {
        // N1: only into a live slot's steer vec, never slot.queue
        // (the subagent lease never drains queue, so a post-release
        // steer there would orphan and block exit forever). Idle
        // pushes drop; after release the executor clears the jobs
        // steer handle, so later steers persist via agent_steer.
        let _ = self.sessions.enqueue_control(&self.sid, text, true, false);
    }
}

pub(super) fn session_run_factory(sessions: Arc<Sessions>) -> SessionRunFactory {
    Arc::new(move |sid: &str, parent: &CancellationToken| {
        let lease = sessions.begin_run_with(sid, parent)?;
        Ok(Box::new(DaemonLease {
            lease,
            sessions: sessions.clone(),
            sid: sid.to_owned(),
        }) as Box<dyn SessionLease>)
    })
}
