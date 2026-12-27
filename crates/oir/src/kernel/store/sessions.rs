use rusqlite::{OptionalExtension, params};

use super::Store;
use super::StoreError;
use super::rows::{SESSION_COLS, new_session_id, non_empty, now_ns, read_session};
use super::types::{SessionInfo, SessionOptions};

/// PK-checks a fresh short id against the store, re-rolling on collision.
fn fresh_session_id(conn: &rusqlite::Connection) -> Result<String, StoreError> {
    loop {
        let sid = new_session_id();
        let exists: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sessions WHERE id = ?1)",
            params![sid],
            |row| row.get(0),
        )?;
        if !exists {
            return Ok(sid);
        }
    }
}

impl Store {
    /// A fresh short session id (`s_` + 6 base36) not present in the store.
    pub(crate) fn new_session_id(&self) -> Result<String, StoreError> {
        let state = self.lock_state();
        fresh_session_id(&state.conn)
    }

    /// Creates a session synchronously; opts.id keeps an imported session's identity.
    pub fn create_session(
        &mut self,
        cwd: &str,
        opts: SessionOptions,
    ) -> Result<String, StoreError> {
        let mut state = self.lock_state();
        let sid = match opts.id {
            Some(id) => id,
            None => fresh_session_id(&state.conn)?,
        };
        state.conn.execute(
            "INSERT INTO sessions(id, created_ns, head, cwd, title, parent_session, spawn_event, agent) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                sid,
                now_ns(),
                non_empty(&opts.head),
                cwd,
                opts.title,
                non_empty(&opts.parent_session),
                non_empty(&opts.spawn_event),
                non_empty(&opts.agent),
            ],
        )?;
        state.heads.remove(&sid);
        Ok(sid)
    }

    /// Looks a session up by exact id first (PK lookup), then by prefix;
    /// overlays pending head/count so buffered appends are visible at once.
    pub fn get_session(&self, id: &str) -> Result<Option<SessionInfo>, StoreError> {
        if id.is_empty() {
            return Ok(None);
        }
        let state = self.lock_state();
        let exact = state
            .conn
            .query_row(
                &format!("{SESSION_COLS} WHERE id = ?1"),
                params![id],
                read_session,
            )
            .optional()?;
        let row = if exact.is_some() {
            exact
        } else {
            let prefix = format!("{id}%");
            state
                .conn
                .query_row(
                    &format!(
                        "{SESSION_COLS} WHERE id LIKE ?1 ORDER BY created_ns DESC, id DESC LIMIT 1"
                    ),
                    params![prefix],
                    read_session,
                )
                .optional()?
        };
        Ok(row.map(|mut info| {
            state.overlay_session(&mut info);
            info
        }))
    }

    /// Newest root session for one cwd (created_ns then id descending),
    /// served by idx_sessions_cwd_created without loading the whole table.
    /// The fixed-id global session is excluded: directory mode must not pick
    /// it just because its cwd was last updated to this directory.
    pub fn latest_session_for_cwd(&self, cwd: &str) -> Result<Option<SessionInfo>, StoreError> {
        let state = self.lock_state();
        let row = state
            .conn
            .query_row(
                &format!(
                    "{SESSION_COLS} WHERE parent_session IS NULL AND cwd = ?1 AND id != 'global' \
                     ORDER BY created_ns DESC, id DESC LIMIT 1"
                ),
                params![cwd],
                read_session,
            )
            .optional()?;
        Ok(row.map(|mut info| {
            state.overlay_session(&mut info);
            info
        }))
    }

    /// Most recent root sessions first; sub-agent sessions are not listed.
    pub fn list_sessions(&self, limit: usize) -> Result<Vec<SessionInfo>, StoreError> {
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let state = self.lock_state();
        let mut stmt = state.conn.prepare(&format!(
            "{SESSION_COLS} WHERE parent_session IS NULL ORDER BY created_ns DESC, id DESC LIMIT ?1"
        ))?;
        let rows = stmt.query_map(params![limit], read_session)?;
        let mut out = Vec::new();
        for row in rows {
            let mut info = row?;
            state.overlay_session(&mut info);
            out.push(info);
        }
        Ok(out)
    }

    /// Sets the title of an untitled session synchronously (the first prompt
    /// names it). False when it already had one.
    pub fn set_title(&mut self, sid: &str, title: &str) -> Result<bool, StoreError> {
        let state = self.lock_state();
        state.conn.execute(
            "UPDATE sessions SET title = ?1 WHERE id = ?2 AND title = ''",
            params![title, sid],
        )?;
        Ok(state.conn.changes() > 0)
    }

    /// Records the current working directory a session last ran in.
    pub fn set_session_cwd(&mut self, sid: &str, cwd: &str) -> Result<(), StoreError> {
        let state = self.lock_state();
        state.conn.execute(
            "UPDATE sessions SET cwd = ?1 WHERE id = ?2",
            params![cwd, sid],
        )?;
        Ok(())
    }

    /// The one shared global session (fixed id `global`), created on first use.
    pub fn global_session(&mut self, cwd: &str) -> Result<SessionInfo, StoreError> {
        if let Some(info) = self.get_session("global")? {
            return Ok(info);
        }
        self.create_session(
            cwd,
            SessionOptions {
                id: Some("global".to_owned()),
                ..Default::default()
            },
        )?;
        self.get_session("global")?.ok_or(StoreError::NotFound)
    }

    /// Resets the global session: clears its head (fresh conversation), or
    /// creates it when absent, and points its cwd at `cwd`.
    pub fn reset_global_session(&mut self, cwd: &str) -> Result<SessionInfo, StoreError> {
        if self.get_session("global")?.is_some() {
            self.set_head("global", "")?;
            self.set_session_cwd("global", cwd)?;
            return self.get_session("global")?.ok_or(StoreError::NotFound);
        }
        self.global_session(cwd)
    }
}
