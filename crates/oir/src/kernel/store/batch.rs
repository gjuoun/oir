use std::collections::HashMap;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::Store;
use super::StoreError;
use super::rows::non_empty;
use super::types::{Event, SessionInfo};

pub(super) const MIN_MS: u64 = 2;
pub(super) const MAX_MS: u64 = 50;
pub(super) const STEP_MS: u64 = 4;
pub(super) const CAP: usize = 64;

/// (canonical session id, cached head or None for empty head).
pub(super) type HeadRow = (String, Option<String>);

/// Shared state of a Store: the connection, batching queue, head cache and
/// flusher wake-up signal. Lock order is only ever this one mutex.
pub(super) struct Inner {
    pub(super) state: Mutex<State>,
    pub(super) cv: Condvar,
    pub(super) thread: Mutex<Option<JoinHandle<()>>>,
    pub(super) handles: AtomicUsize,
}

pub(super) struct State {
    pub(super) conn: Connection,
    pub(super) pending: Vec<Event>,
    pub(super) heads: HashMap<String, Option<String>>,
    pub(super) aliases: HashMap<String, String>,
    pub(super) sticky: Option<String>,
    pub(super) stop: bool,
    pub(super) deadline: Option<Instant>,
}

impl Inner {
    pub(super) fn new(conn: Connection) -> Arc<Self> {
        Arc::new(Inner {
            state: Mutex::new(State {
                conn,
                pending: Vec::new(),
                heads: HashMap::new(),
                aliases: HashMap::new(),
                sticky: None,
                stop: false,
                deadline: None,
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
        Store {
            inner: Inner::new(conn),
        }
    }

    /// Starts the per-Store background writer thread (small stack; one
    /// thread per Store, not per session).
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
    /// Resolves a session id (exact, then prefix) to its canonical id and
    /// head, preferring the in-memory cache so steady-state appends do not
    /// SELECT the sessions table.
    pub(super) fn resolve_head(&mut self, sid: &str) -> Result<Option<HeadRow>, StoreError> {
        if let Some(canonical) = self.aliases.get(sid).cloned()
            && let Some(head) = self.heads.get(&canonical)
        {
            return Ok(Some((canonical, head.clone())));
        }
        if let Some(head) = self.heads.get(sid) {
            return Ok(Some((sid.to_string(), head.clone())));
        }
        let Some((canonical, head)) = self.lookup_head_db(sid)? else {
            return Ok(None);
        };
        self.heads.insert(canonical.clone(), head.clone());
        self.aliases.insert(sid.to_string(), canonical.clone());
        Ok(Some((canonical, head)))
    }

    fn lookup_head_db(&self, id: &str) -> Result<Option<HeadRow>, StoreError> {
        if id.is_empty() {
            return Ok(None);
        }
        let conn = &self.conn;
        let exact = conn
            .prepare_cached("SELECT id, head FROM sessions WHERE id = ?1")?
            .query_row(params![id], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })
            .optional()?;
        if exact.is_some() {
            return Ok(exact);
        }
        let prefix = format!("{id}%");
        conn.prepare_cached(
            "SELECT id, head FROM sessions WHERE id LIKE ?1 ORDER BY created_ns DESC, id DESC LIMIT 1",
        )?
        .query_row(params![prefix], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })
        .optional()
        .map_err(StoreError::from)
    }

    /// Merges buffered head and pending event count into a DB session row.
    pub(super) fn overlay_session(&self, info: &mut SessionInfo) {
        if let Some(head) = self.heads.get(&info.id) {
            info.head = head.clone().unwrap_or_default();
        }
        let mut pending = 0usize;
        let mut latest = info.updated_ns;
        for ev in &self.pending {
            if ev.session_id == info.id {
                pending += 1;
                latest = latest.max(ev.ts_ns);
            }
        }
        info.n_events += i64::try_from(pending).unwrap_or(i64::MAX);
        info.updated_ns = latest;
    }

    /// Schedules a flush for one new pending event: depth >= cap writes
    /// immediately, otherwise the earliest dynamic deadline is tightened.
    pub(super) fn note_append(&mut self) -> Result<(), StoreError> {
        let depth = self.pending.len();
        if depth >= CAP {
            return self.flush_locked();
        }
        let deadline = Instant::now() + Duration::from_millis(delay_ms(depth));
        self.deadline = Some(self.deadline.map_or(deadline, |cur| cur.min(deadline)));
        Ok(())
    }

    /// Writes every pending event and its session head in one immediate
    /// transaction. A failure keeps the pending queue and records a sticky
    /// error returned by the next flush/write operation.
    pub(super) fn flush_locked(&mut self) -> Result<(), StoreError> {
        if let Some(msg) = self.sticky.clone() {
            return Err(StoreError::Io(std::io::Error::other(msg)));
        }
        if self.pending.is_empty() {
            self.deadline = None;
            return Ok(());
        }
        match self.write_pending() {
            Ok(()) => {
                self.pending.clear();
                self.deadline = None;
                Ok(())
            }
            Err(err) => {
                self.sticky = Some(err.to_string());
                Err(err)
            }
        }
    }

    fn write_pending(&mut self) -> Result<(), StoreError> {
        let Self { conn, pending, .. } = self;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let mut latest: Vec<(String, String)> = Vec::new();
        {
            let mut insert = tx.prepare_cached(
                "INSERT INTO events(id, parent_id, session_id, ts_ns, kind, plugin_id, \
                 tokens_in, tokens_out, tainted, payload) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )?;
            for ev in pending.iter() {
                insert.execute(params![
                    ev.id.as_str(),
                    non_empty(&ev.parent_id),
                    ev.session_id.as_str(),
                    ev.ts_ns,
                    ev.kind.as_str(),
                    non_empty(&ev.plugin_id),
                    ev.tokens_in,
                    ev.tokens_out,
                    ev.tainted,
                    ev.payload.as_bytes(),
                ])?;
                if let Some(entry) = latest.iter_mut().find(|(sid, _)| sid == &ev.session_id) {
                    entry.1 = ev.id.clone();
                } else {
                    latest.push((ev.session_id.clone(), ev.id.clone()));
                }
            }
        }
        {
            let mut update = tx.prepare_cached("UPDATE sessions SET head = ?1 WHERE id = ?2")?;
            for (sid, head) in &latest {
                update.execute(params![head, sid])?;
            }
        }
        tx.commit()?;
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
