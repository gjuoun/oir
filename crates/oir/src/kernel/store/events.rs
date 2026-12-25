use rusqlite::{Connection, OptionalExtension, params};

use super::Store;
use super::StoreError;
use super::batch::State;
use super::rows::{EVENT_COLS, new_id, now_ns, read_event};
use super::types::{AppendOptions, Event};

impl Store {
    /// Buffers an event as a child of the session head and advances the
    /// head in memory. The background flusher writes pending events in one
    /// transaction (dynamic timer min/max/cap, or [Store::flush]); reads
    /// merge pending events so read-your-writes holds without a flush.
    /// Returns the new event.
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
        let Some((canonical, head)) = state.resolve_head(sid)? else {
            return Err(StoreError::NotFound);
        };
        let ev = Event {
            id: new_id("e_"),
            parent_id: head.unwrap_or_default(),
            session_id: canonical.clone(),
            ts_ns: now_ns(),
            kind: kind.to_string(),
            plugin_id: opts.plugin_id,
            tokens_in: opts.tokens_in,
            tokens_out: opts.tokens_out,
            tainted: opts.tainted,
            payload: payload.to_string(),
        };
        state.pending.push(ev.clone());
        state.heads.insert(canonical, Some(ev.id.clone()));
        let outcome = state.note_append();
        if outcome.is_ok() {
            self.inner.cv.notify_one();
        }
        drop(state);
        outcome?;
        Ok(ev)
    }

    /// Writes all pending appends to SQLite in one transaction.
    pub fn flush(&mut self) -> Result<(), StoreError> {
        let mut state = self.lock_state();
        state.flush_locked()
    }

    /// Root-to-leaf path ending at leaf: the conversation as the model sees
    /// it (DB path plus any pending events hanging off it).
    pub fn path(&self, leaf: &str) -> Result<Vec<Event>, StoreError> {
        let state = self.lock_state();
        state.path_locked(leaf)
    }

    /// The path to a session's head (empty when the session or head is absent).
    pub fn head_path(&self, sid: &str) -> Result<Vec<Event>, StoreError> {
        let mut state = self.lock_state();
        let Some((_, head)) = state.resolve_head(sid)? else {
            return Ok(Vec::new());
        };
        match head {
            Some(head) if !head.is_empty() => state.path_locked(&head),
            _ => Ok(Vec::new()),
        }
    }

    /// Flushes pending events, then moves the head; empty string clears it
    /// (the next append starts a new root). Accepts a full event id, an id
    /// prefix, or an id suffix (>= 4 chars), and stores the resolved full
    /// event id. The event must belong to sid.
    pub fn set_head(&mut self, sid: &str, head: &str) -> Result<(), StoreError> {
        let mut state = self.lock_state();
        state.flush_locked()?;
        let resolved = if head.is_empty() {
            None
        } else {
            if head.len() < 4 {
                return Err(StoreError::NotInSession);
            }
            let exact: Option<(String, String)> = state
                .conn
                .query_row(
                    "SELECT id, session_id FROM events WHERE id = ?1",
                    params![head],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let (event_id, session_id) = if let Some(found) = exact {
                found
            } else {
                // Fall back to prefix/suffix match without loading the payload BLOB.
                let prefix = format!("{head}%");
                let suffix = format!("%{head}");
                state
                    .conn
                    .query_row(
                        "SELECT id, session_id FROM events WHERE id LIKE ?1 OR id LIKE ?2 \
                         ORDER BY id DESC LIMIT 1",
                        params![prefix, suffix],
                        |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
                    )
                    .optional()?
                    .ok_or(StoreError::NotInSession)?
            };
            if session_id != sid {
                return Err(StoreError::NotInSession);
            }
            Some(event_id)
        };
        let changed = state.conn.execute(
            "UPDATE sessions SET head = ?1 WHERE id = ?2",
            params![resolved, sid],
        )?;
        if changed > 0 {
            let canonical = state
                .aliases
                .get(sid)
                .cloned()
                .unwrap_or_else(|| sid.to_string());
            state.heads.insert(canonical, resolved);
        }
        Ok(())
    }
}

impl State {
    /// Root-to-leaf path over the pending overlay: walk pending parents by
    /// id, then append the persisted chain ending at the first non-pending
    /// ancestor.
    pub(super) fn path_locked(&self, leaf: &str) -> Result<Vec<Event>, StoreError> {
        if leaf.is_empty() {
            return Ok(Vec::new());
        }
        let mut chain: Vec<&Event> = Vec::new();
        let mut cur = leaf.to_string();
        while !cur.is_empty() {
            match self.pending.iter().rev().find(|ev| ev.id == cur) {
                Some(ev) => {
                    chain.push(ev);
                    cur = ev.parent_id.clone();
                }
                None => break,
            }
        }
        let mut out = if cur.is_empty() {
            Vec::new()
        } else {
            db_path(&self.conn, &cur)?
        };
        for ev in chain.iter().rev() {
            out.push((*ev).clone());
        }
        Ok(out)
    }
}

/// Root-to-leaf persisted path ending at leaf (empty when absent).
fn db_path(conn: &Connection, leaf: &str) -> Result<Vec<Event>, StoreError> {
    let mut stmt = conn.prepare_cached(&format!(
        "WITH RECURSIVE path(id, depth) AS ( \
           SELECT id, 0 FROM events WHERE id = ?1 \
           UNION ALL \
           SELECT e.parent_id, p.depth + 1 FROM events e JOIN path p ON e.id = p.id \
             WHERE e.parent_id IS NOT NULL \
         ) SELECT {EVENT_COLS} FROM events JOIN path USING(id) ORDER BY path.depth DESC"
    ))?;
    let rows = stmt.query_map(params![leaf], read_event)?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row?);
    }
    Ok(out)
}
