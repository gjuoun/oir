use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use super::StoreError;
use super::batch::{PendingEvent, State};
use super::rows::{EVENT_COLS, now_ns, read_event};
use super::types::{AppendOptions, Event};

impl Store {
    /// Buffers an event as a child of the session head, allocating its
    /// id/seq from durable lease blocks (renewed inside flush_locked
    /// when a window is exhausted, before allocation). The background
    /// flusher writes pending events in one transaction; reads merge
    /// pending events so read-your-writes holds without a flush.
    pub fn append(
        &mut self,
        sid: &str,
        kind: &str,
        payload: &str,
        opts: AppendOptions,
    ) -> Result<Event, StoreError> {
        let mut state = self.lock_state();
        if let Some(msg) = state.sticky.clone() {
            return Err(StoreError::Io(std::io::Error::other(msg)));
        }
        let Some(canonical) = state.resolve_session(sid)? else {
            return Err(StoreError::NotFound);
        };
        {
            let Some(c) = state.sessions.get(&canonical) else {
                return Err(StoreError::NotFound);
            };
            if state.global_exhausted() || c.next_seq > c.leased_until {
                state.flush_locked()?;
            }
        }
        let ev = {
            let id = state.ev_next;
            state.ev_next += 1;
            let Some(c) = state.sessions.get_mut(&canonical) else {
                return Err(StoreError::NotFound);
            };
            let seq = c.next_seq;
            c.next_seq += 1;
            let depth = c.head_depth + 1;
            let ev = Event {
                id,
                parent_id: c.head,
                session_id: canonical.clone(),
                seq,
                depth,
                ts_ns: now_ns(),
                kind: kind.to_string(),
                job_status: opts.job_status.clone(),
                job_ref: opts.job_ref,
                tokens_in: opts.tokens_in,
                tokens_out: opts.tokens_out,
                cost_micro: opts.cost_micro,
                tainted: opts.tainted,
                payload: payload.to_string(),
            };
            c.head = Some(id);
            c.head_seq = seq;
            c.head_depth = depth;
            c.pend_n += 1;
            c.pend_tok_in += opts.tokens_in;
            c.pend_tok_out += opts.tokens_out;
            c.pend_cost += opts.cost_micro;
            c.pend_updated_ns = c.pend_updated_ns.max(ev.ts_ns);
            ev
        };
        state.pending.push(PendingEvent {
            ev: ev.clone(),
            job_name: opts.job_name,
        });
        let outcome = state.note_append();
        if outcome.is_ok() {
            self.inner.cv.notify_one();
        }
        drop(state);
        outcome?;
        Ok(ev)
    }

    /// Append a JSON-valued payload with default options.
    pub fn append_json(
        &mut self,
        sid: &str,
        kind: &str,
        payload: &serde_json::Value,
    ) -> Result<Event, StoreError> {
        self.append(sid, kind, &payload.to_string(), AppendOptions::default())
    }

    /// Writes all pending appends to SQLite in one transaction.
    pub fn flush(&mut self) -> Result<(), StoreError> {
        let mut state = self.lock_state();
        state.flush_locked()
    }

    /// Root-to-leaf path ending at leaf (0 = no event): the conversation
    /// as the model sees it (DB path plus any pending events hanging off it).
    pub fn path(&self, leaf: i64) -> Result<Vec<Event>, StoreError> {
        let state = self.lock_state();
        state.path_locked(leaf)
    }

    /// The path to a session's head (empty when the session or head is absent).
    pub fn head_path(&self, sid: &str) -> Result<Vec<Event>, StoreError> {
        let mut state = self.lock_state();
        let Some(canonical) = state.resolve_session(sid)? else {
            return Ok(Vec::new());
        };
        let head = state.sessions.get(&canonical).and_then(|c| c.head);
        match head {
            Some(h) => state.path_locked(h),
            None => Ok(Vec::new()),
        }
    }

    /// Flushes pending events, then moves the head to an exact event id
    /// (None clears it; the next append starts a new root). The event
    /// must belong to sid. Seq lease windows are untouched, so rewound
    /// seqs are never reissued.
    pub fn set_head(&mut self, sid: &str, head: Option<i64>) -> Result<(), StoreError> {
        let mut state = self.lock_state();
        state.flush_locked()?;
        state.rewinds += 1;
        let Some(canonical) = state.resolve_session(sid)? else {
            return Err(StoreError::NotFound);
        };
        match head {
            None => {
                let changed = state.conn.execute(
                    "UPDATE sessions SET head = NULL, head_seq = 0 WHERE id = ?1",
                    params![canonical],
                )?;
                if changed == 0 {
                    return Err(StoreError::NotFound);
                }
                if let Some(c) = state.sessions.get_mut(&canonical) {
                    c.head = None;
                    c.head_seq = 0;
                    c.head_depth = -1;
                }
                Ok(())
            }
            Some(id) => {
                let found: Option<(String, i64, i64)> = state
                    .conn
                    .query_row(
                        "SELECT session_id, seq, depth FROM events WHERE id = ?1",
                        params![id],
                        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
                    )
                    .optional()?;
                let Some((session_id, seq, depth)) = found else {
                    return Err(StoreError::NotInSession);
                };
                if session_id != canonical {
                    return Err(StoreError::NotInSession);
                }
                let changed = state.conn.execute(
                    "UPDATE sessions SET head = ?1, head_seq = ?2 WHERE id = ?3",
                    params![id, seq, canonical],
                )?;
                if changed == 0 {
                    return Err(StoreError::NotFound);
                }
                if let Some(c) = state.sessions.get_mut(&canonical) {
                    c.head = Some(id);
                    c.head_seq = seq;
                    c.head_depth = depth;
                }
                Ok(())
            }
        }
    }

    /// Cursor read within one session, merging the pending overlay
    /// under the same lock; truncated to limit. No dupes/gaps in seq order.
    pub fn events_after_seq(
        &self,
        sid: &str,
        after_seq: i64,
        limit: usize,
    ) -> Result<Vec<Event>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit_i = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut state = self.lock_state();
        let __c1 = state.resolve_session(sid)?;
        let canonical = __c1.unwrap_or_else(|| sid.to_string());
        let mut stmt = state.conn.prepare_cached(&format!(
            "SELECT {EVENT_COLS} FROM events WHERE session_id = ?1 AND seq > ?2                  ORDER BY seq ASC LIMIT ?3"
        ))?;
        let mut out: Vec<Event> = stmt
            .query_map(params![canonical, after_seq, limit_i], read_event)?
            .collect::<Result<_, _>>()?;
        for p in &state.pending {
            if p.ev.session_id == canonical && p.ev.seq > after_seq {
                out.push(p.ev.clone());
            }
        }
        out.sort_by_key(|e| e.seq);
        out.truncate(limit);
        Ok(out)
    }

    /// Global cursor read ordered by id, merging pending overlay.
    pub fn events_after_id(&self, after_id: i64, limit: usize) -> Result<Vec<Event>, StoreError> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let limit_i = i64::try_from(limit).unwrap_or(i64::MAX);
        let state = self.lock_state();
        let mut stmt = state.conn.prepare_cached(&format!(
            "SELECT {EVENT_COLS} FROM events WHERE id > ?1 ORDER BY id ASC LIMIT ?2"
        ))?;
        let mut out: Vec<Event> = stmt
            .query_map(params![after_id, limit_i], read_event)?
            .collect::<Result<_, _>>()?;
        for p in &state.pending {
            if p.ev.id > after_id {
                out.push(p.ev.clone());
            }
        }
        out.sort_by_key(|e| e.id);
        out.truncate(limit);
        Ok(out)
    }
}

impl State {
    /// Root-to-leaf path over the pending overlay: walk pending parents
    /// by id, then append the persisted chain (ordered by depth).
    pub(super) fn path_locked(&self, leaf: i64) -> Result<Vec<Event>, StoreError> {
        if leaf == 0 {
            return Ok(Vec::new());
        }
        let mut chain: Vec<&Event> = Vec::new();
        let mut cur = leaf;
        while cur != 0 {
            match self.pending.iter().rev().find(|p| p.ev.id == cur) {
                Some(p) => {
                    chain.push(&p.ev);
                    cur = p.ev.parent_id.unwrap_or(0);
                }
                None => break,
            }
        }
        let mut out = if cur == 0 {
            Vec::new()
        } else {
            db_path(&self.conn, cur)?
        };
        for ev in chain.iter().rev() {
            out.push((*ev).clone());
        }
        Ok(out)
    }

    /// Persisted events of one session with seq > after_seq, ascending.
    pub(super) fn events_after_seq_db(
        &self,
        canonical: &str,
        after_seq: i64,
    ) -> Result<Vec<Event>, StoreError> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {EVENT_COLS} FROM events WHERE session_id = ?1 AND seq > ?2 ORDER BY seq ASC"
        ))?;
        let out = stmt
            .query_map(params![canonical, after_seq], read_event)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(out)
    }
}

/// Root-to-leaf persisted path ending at leaf, ordered by the depth column.
fn db_path(conn: &Connection, leaf: i64) -> Result<Vec<Event>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        "WITH RECURSIVE path(id) AS (            SELECT id FROM events WHERE id = ?1            UNION ALL            SELECT e.parent_id FROM events e JOIN path p ON e.id = p.id              WHERE e.parent_id IS NOT NULL          ) SELECT {EVENT_COLS} FROM events JOIN path USING(id) ORDER BY depth ASC"
    ))?;
    let out = stmt
        .query_map(params![leaf], read_event)?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(out)
}
