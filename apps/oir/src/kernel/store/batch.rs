use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use super::Store;
use super::StoreError;
use super::hub::EventHub;
use super::leases::SessCache;
use super::types::{Event, SessionInfo};
use rusqlite::Connection;

pub(super) const MIN_MS: u64 = 2;
pub(super) const MAX_MS: u64 = 50;
pub(super) const STEP_MS: u64 = 4;
pub(super) const CAP: usize = 64;

/// Buffered append; job_name rides along for the Step-3 jobs projection (not a column).
pub(super) struct PendingEvent {
    pub(super) ev: Event,
    #[allow(dead_code)]
    pub(super) job_name: String,
}

/// Shared Store state: connection, pending queue, session caches, id lease window.
pub(super) struct Inner {
    pub(super) hub: EventHub,
    pub(super) state: Mutex<State>,
    pub(super) cv: Condvar,
    pub(super) thread: Mutex<Option<JoinHandle<()>>>,
    pub(super) handles: AtomicUsize,
}

pub(super) struct State {
    pub(super) hub: EventHub,
    pub(super) conn: Connection,
    pub(super) pending: Vec<PendingEvent>,
    pub(super) sessions: HashMap<String, SessCache>,
    pub(super) aliases: HashMap<String, String>,
    pub(super) sticky: Option<String>,
    pub(super) stop: bool,
    pub(super) deadline: Option<Instant>,
    pub(super) ev_next: i64,
    pub(super) ev_leased_until: i64,
}

impl Inner {
    pub(super) fn new(conn: Connection, ev_next: i64) -> Arc<Self> {
        let hub = EventHub::new();
        Arc::new(Inner {
            hub: hub.clone(),
            state: Mutex::new(State {
                hub,
                conn,
                pending: Vec::new(),
                sessions: HashMap::new(),
                aliases: HashMap::new(),
                sticky: None,
                stop: false,
                deadline: None,
                ev_next,
                ev_leased_until: ev_next - 1,
            }),
            cv: Condvar::new(),
            thread: Mutex::new(None),
            handles: AtomicUsize::new(1),
        })
    }

    /// Last-handle shutdown: best-effort flush, stop and join the writer.
    pub(super) fn shutdown(&self) {
        {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = state.flush_locked();
            state.stop = true;
            self.cv.notify_all();
        }
        let handle = {
            let mut slot = self.thread.lock().unwrap_or_else(PoisonError::into_inner);
            slot.take()
        };
        if let Some(handle) = handle {
            let _ = handle.join();
        }
    }
}

impl Store {
    pub(super) fn from_conn(conn: Connection) -> Store {
        let ev_next: i64 = conn
            .query_row(
                "SELECT next_value FROM counters WHERE name = 'event_id'",
                [],
                |r| r.get(0),
            )
            .unwrap_or(1);
        Store {
            inner: Inner::new(conn, ev_next),
        }
    }

    /// Starts the per-Store background writer thread (one per Store).
    pub(super) fn start_flusher(&self) -> Result<(), StoreError> {
        let weak = Arc::downgrade(&self.inner);
        let handle = std::thread::Builder::new()
            .name("oir-store-flush".to_string())
            .stack_size(64 * 1024)
            .spawn(move || super::writer::flusher_loop(&weak))
            .map_err(StoreError::Io)?;
        let mut slot = self
            .inner
            .thread
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        *slot = Some(handle);
        Ok(())
    }
}

/// Dynamic timer delay for a queue depth: clamp(max - (depth-1)*step, min, max).
pub(super) fn delay_ms(depth: usize) -> u64 {
    if depth == 0 {
        return 0;
    }
    let depth = u64::try_from(depth).unwrap_or(u64::MAX);
    let back = depth.saturating_sub(1).saturating_mul(STEP_MS);
    MAX_MS.saturating_sub(back).clamp(MIN_MS, MAX_MS)
}

impl State {
    /// Applies SessCache pending aggregates over a DB session row.
    pub(super) fn overlay_session(&self, info: &mut SessionInfo) {
        if let Some(c) = self.sessions.get(&info.id) {
            info.head = c.head;
            info.head_seq = c.head_seq;
            info.n_events += c.pend_n;
            info.tokens_in_total += c.pend_tok_in;
            info.tokens_out_total += c.pend_tok_out;
            info.cost_micro_total += c.pend_cost;
            if c.pend_n > 0 {
                info.updated_ns = info.updated_ns.max(c.pend_updated_ns);
            }
        }
    }

    /// Schedules a flush: depth >= cap writes now, else tighten the earliest deadline.
    pub(super) fn note_append(&mut self) -> Result<(), StoreError> {
        let depth = self.pending.len();
        if depth >= CAP {
            return self.flush_locked();
        }
        let deadline = Instant::now() + Duration::from_millis(delay_ms(depth));
        self.deadline = Some(self.deadline.map_or(deadline, |cur| cur.min(deadline)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CAP, MAX_MS, MIN_MS, delay_ms};

    #[test]
    fn policy_delay_within_bounds_and_shrinks_with_depth() {
        assert_eq!(delay_ms(0), 0);
        assert_eq!(delay_ms(1), MAX_MS);
        let mut prev = MAX_MS;
        for depth in 1..CAP {
            let d = delay_ms(depth);
            assert!((MIN_MS..=MAX_MS).contains(&d), "depth={depth} delay={d}");
            assert!(d <= prev, "depth={depth} delay={d} prev={prev}");
            prev = d;
        }
        assert_eq!(delay_ms(CAP - 1), MIN_MS);
        assert_eq!(delay_ms(CAP), MIN_MS);
        assert_eq!(delay_ms(CAP + 10), MIN_MS);
    }
}
