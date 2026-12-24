use rusqlite::{OptionalExtension, TransactionBehavior, params};

use super::Store;
use super::StoreError;
use super::rows::{EVENT_COLS, new_id, non_empty, now_ns, read_event};
use super::types::{AppendOptions, Event};

impl Store {
    /// Appends an event as a child of the session head and advances the head,
    /// atomically. Returns the new event.
    pub fn append(
        &mut self,
        sid: &str,
        kind: &str,
        payload: &str,
        opts: AppendOptions,
    ) -> Result<Event, StoreError> {
        let info = self.get_session_head(sid)?.ok_or(StoreError::NotFound)?;
        let ev = Event {
            id: new_id("e_"),
            parent_id: info.head,
            session_id: info.id,
            ts_ns: now_ns(),
            kind: kind.to_string(),
            plugin_id: opts.plugin_id,
            tokens_in: opts.tokens_in,
            tokens_out: opts.tokens_out,
            tainted: opts.tainted,
            payload: payload.to_string(),
        };
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO events(id, parent_id, session_id, ts_ns, kind, plugin_id, tokens_in, tokens_out, tainted, payload) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                ev.id,
                non_empty(&ev.parent_id),
                ev.session_id,
                ev.ts_ns,
                ev.kind,
                non_empty(&ev.plugin_id),
                ev.tokens_in,
                ev.tokens_out,
                ev.tainted,
                ev.payload.as_bytes(),
            ],
        )?;
        tx.execute(
            "UPDATE sessions SET head = ?1 WHERE id = ?2",
            params![ev.id, ev.session_id],
        )?;
        tx.commit()?;
        Ok(ev)
    }

    /// Root-to-leaf path ending at `leaf`: the conversation as the model sees it.
    pub fn path(&self, leaf: &str) -> Result<Vec<Event>, StoreError> {
        if leaf.is_empty() {
            return Ok(Vec::new());
        }
        let mut stmt = self.conn.prepare(&format!(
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

    /// The path to a session's head (empty when the session or head is absent).
    pub fn head_path(&self, sid: &str) -> Result<Vec<Event>, StoreError> {
        let Some(info) = self.get_session_head(sid)? else {
            return Ok(Vec::new());
        };
        self.path(&info.head)
    }

    /// Moves the head; `""` clears it (the next append starts a new root).
    /// Accepts a full event id, an id prefix, or an id suffix (>= 4 chars),
    /// and stores the resolved full event id. The event must belong to `sid`.
    pub fn set_head(&mut self, sid: &str, head: &str) -> Result<(), StoreError> {
        let resolved = if head.is_empty() {
            None
        } else {
            if head.len() < 4 {
                return Err(StoreError::NotInSession);
            }
            let exact: Option<(String, String)> = self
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
                self.conn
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
        self.conn.execute(
            "UPDATE sessions SET head = ?1 WHERE id = ?2",
            params![resolved, sid],
        )?;
        Ok(())
    }

    /// Fast O(log N) lookup of a session's id and head (exact id, then prefix).
    fn get_session_head(&self, id: &str) -> Result<Option<SessionHead>, StoreError> {
        if id.is_empty() {
            return Ok(None);
        }
        let exact = self
            .conn
            .query_row(
                "SELECT id, head FROM sessions WHERE id = ?1",
                params![id],
                read_session_head,
            )
            .optional()?;
        if exact.is_some() {
            return Ok(exact);
        }
        let prefix = format!("{id}%");
        self.conn
            .query_row(
                "SELECT id, head FROM sessions WHERE id LIKE ?1 ORDER BY id DESC LIMIT 1",
                params![prefix],
                read_session_head,
            )
            .optional()
            .map_err(StoreError::from)
    }
}

/// A session's id and head (no event count subquery).
struct SessionHead {
    id: String,
    head: String,
}

fn read_session_head(row: &rusqlite::Row<'_>) -> rusqlite::Result<SessionHead> {
    Ok(SessionHead {
        id: row.get(0)?,
        head: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
    })
}
