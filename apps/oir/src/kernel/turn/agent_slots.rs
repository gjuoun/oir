//! Daemon-wide FIFO slot pool for subagent jobs (S5, split from
//! agent_executor for the 300-line gate): one global active counter;
//! each caller is admitted when the global count is below ITS limit,
//! waiting FIFO among eligible waiters. Waiting is cancel-interruptible.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

use tokio_util::sync::CancellationToken;

// S5: one daemon-wide slot counter. Queued+running agent jobs count
// against it in full; each caller is admitted when the global active
// count is below ITS limit, waiting FIFO behind earlier eligible
// waiters. Waiting is cancel-interruptible and creates no session.
struct SlotWaiter {
    limit: usize,
    notify: tokio::sync::Notify,
}

struct SlotPool {
    active: usize,
    queue: VecDeque<Arc<SlotWaiter>>,
}

fn slot_pool() -> &'static Mutex<SlotPool> {
    static POOL: OnceLock<Mutex<SlotPool>> = OnceLock::new();
    POOL.get_or_init(|| {
        Mutex::new(SlotPool {
            active: 0,
            queue: VecDeque::new(),
        })
    })
}

fn lock_pool() -> std::sync::MutexGuard<'static, SlotPool> {
    slot_pool()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn wake_all(pool: &SlotPool) {
    for waiter in &pool.queue {
        waiter.notify.notify_one();
    }
}

/// Held slot permit: dropping it frees one global slot and wakes
/// all waiters to recheck eligibility.
pub(super) struct SlotPermit;

impl Drop for SlotPermit {
    fn drop(&mut self) {
        let mut pool = lock_pool();
        pool.active = pool.active.saturating_sub(1);
        wake_all(&pool);
    }
}

/// Removes a cancelled/abandoned waiter from the FIFO queue so a
/// dropped acquire future can never wedge the front of the queue.
struct SlotWaiterGuard(Arc<SlotWaiter>);

impl Drop for SlotWaiterGuard {
    fn drop(&mut self) {
        let mut pool = lock_pool();
        pool.queue.retain(|w| !Arc::ptr_eq(w, &self.0));
        wake_all(&pool);
    }
}

/// Wait FIFO for a daemon-wide slot under the caller's own limit.
/// Returns the permit the executor thread holds for the job lifetime;
/// None when cancelled while waiting.
pub(super) async fn acquire_slot(limit: u32, cancel: &CancellationToken) -> Option<SlotPermit> {
    let limit = limit.max(1) as usize;
    let waiter = Arc::new(SlotWaiter {
        limit,
        notify: tokio::sync::Notify::new(),
    });
    let mut guard = Some(SlotWaiterGuard(waiter.clone()));
    loop {
        {
            let mut pool = lock_pool();
            let pos = pool.queue.iter().position(|w| Arc::ptr_eq(w, &waiter));
            // FIFO among eligible waiters: an earlier waiter blocks
            // me only if it could take a slot right now (its own
            // limit admits the current count). An earlier waiter
            // whose limit is already exceeded does not head-of-line
            // block later callers with larger limits.
            let eligible_before = match pos {
                Some(at) => pool.queue.iter().take(at).any(|w| pool.active < w.limit),
                None => pool.queue.iter().any(|w| pool.active < w.limit),
            };
            if pool.active < limit && !eligible_before {
                if let Some(at) = pos {
                    pool.queue.remove(at);
                }
                pool.active += 1;
                drop(pool);
                drop(guard.take());
                return Some(SlotPermit);
            }
            if pos.is_none() {
                pool.queue.push_back(waiter.clone());
            }
        }
        tokio::select! {
            () = waiter.notify.notified() => {}
            () = cancel.cancelled() => return None,
        }
    }
}
