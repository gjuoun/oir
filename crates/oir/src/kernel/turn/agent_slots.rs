//! Bounded concurrency for codemode inner foreground agent calls (OIR-76).
//!
//! One `AgentSlots` is created per turn from `TurnSetup.limits.max_parallel`
//! (`subagent_max_parallel`). A tokio `Semaphore` is fair/FIFO: calls beyond
//! the limit wait for a permit instead of being rejected, and only calls
//! that hold a permit allocate a child session or worktree (keeping the
//! queued bridge memory to the shared host handle plus the request value).
//! Permits are `OwnedSemaphorePermit` RAII guards, so every success, error
//! and cancellation path releases its slot.

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

/// Per-turn FIFO gate for foreground child runs started from codemode.
#[derive(Clone)]
pub(super) struct AgentSlots {
    sem: Arc<Semaphore>,
}

impl AgentSlots {
    pub(super) fn new(max_parallel: u32) -> Self {
        Self {
            sem: Arc::new(Semaphore::new(max_parallel.max(1) as usize)),
        }
    }

    /// Wait in FIFO order for a slot; `None` when the turn is cancelled
    /// while the call is queued.
    pub(super) async fn acquire(&self, cancel: &CancellationToken) -> Option<OwnedSemaphorePermit> {
        tokio::select! {
            permit = self.sem.clone().acquire_owned() => permit.ok(),
            () = cancel.cancelled() => None,
        }
    }
}
