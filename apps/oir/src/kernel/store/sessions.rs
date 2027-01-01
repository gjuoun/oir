use rusqlite::{OptionalExtension, params};

use super::Store;
use super::StoreError;
use super::leases::SessCache;
use super::rows::{SESSION_COLS, new_session_id, non_empty, now_ns, query_col, read_session};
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

/// The profile a new session records (OIR-191): parent's when named/found (children inherit),
/// else the caller's requested profile at INSERT via `SessionOptions` (empty = `default`).
fn session_profile(
    conn: &rusqlite::Connection,
    parent_session: &str,
    requested: &str,
) -> Result<String, StoreError> {
    if !parent_session.is_empty() {
        let parent: Option<String> = query_col(
            conn,
            "SELECT profile FROM sessions WHERE id = ?1",
            params![parent_session],
        )?;
        if let Some(profile) = parent.filter(|p| !p.is_empty()) {
            return Ok(profile);
        }
    }
    Ok(normalize_recorded_profile(requested))
}

/// Normalizes a profile name for recording (strips an `oir-` preset
/// prefix; empty means `default`).
pub(super) fn normalize_recorded_profile(raw: &str) -> String {
    let trimmed = raw.trim();
    let name = trimmed.strip_prefix("oir-").unwrap_or(trimmed);
    if name.is_empty() {
        "default".to_owned()
    } else {
        name.to_owned()
    }
}

impl Store {
    /// A fresh short session id (`s_` + 6 base36) not present in the store.
    pub(crate) fn new_session_id(&self) -> Result<String, StoreError> {
        let state = self.lock_state();
        fresh_session_id(&state.conn)
    }

    /// Creates a session synchronously; opts.id keeps an imported
    /// session's identity. Does not flush: spawn/head may name pending
    /// events (those columns deliberately carry no FK). Seeds the
    /// first 256-seq lease and the root_session denormalization.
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
        let created = now_ns();
        // Profile (OIR-191): a child session inherits its parent's
        // recorded profile; a root session records the caller's
        // profile (empty = `default`).
        let profile = session_profile(&state.conn, &opts.parent_session, &opts.profile)?;
        let root_session = if opts.parent_session.is_empty() {
            sid.clone()
        } else {
            let root: Option<String> = query_col(
                &state.conn,
                "SELECT root_session FROM sessions WHERE id = ?1",
                params![opts.parent_session],
            )?;
            root.unwrap_or_else(|| sid.clone())
        };
        let head_depth = state.head_depth_for(opts.head)?;
        state.conn.execute(
            "INSERT INTO sessions(id, created_ns, updated_ns, head, head_seq, \
             seq_leased_until, cwd, title, parent_session, spawn_event, agent, name, model, effort, root_session, profile) \
             VALUES (?1, ?2, ?2, ?3, 0, 256, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                sid,
                created,
                opts.head,
                cwd,
                opts.title,
                non_empty(&opts.parent_session),
                opts.spawn_event,
                non_empty(&opts.agent),
                non_empty(&opts.name),
                non_empty(&opts.model),
                non_empty(&opts.effort),
                root_session,
                profile,
            ],
        )?;
        state
            .sessions
            .insert(sid.clone(), SessCache::fresh(opts.head, head_depth));
        state.aliases.remove(&sid);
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
    pub fn latest_session_for_cwd(&self, cwd: &str) -> Result<Option<SessionInfo>, StoreError> {
        let state = self.lock_state();
        let row = state
            .conn
            .query_row(
                &format!(
                    "{SESSION_COLS} WHERE parent_session IS NULL AND cwd = ?1 \
        AND COALESCE(agent, '') NOT LIKE 'peer:%' \
                     ORDER BY created_ns DESC,
        id DESC LIMIT 1"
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

    /// Stamps the config profile a root session was created under
    /// (OIR-191; child sessions inherit at creation). An `oir-`
    /// preset prefix is stripped; empty records `default`.
    pub fn set_profile(&mut self, sid: &str, profile: &str) -> Result<(), StoreError> {
        let profile = normalize_recorded_profile(profile);
        let state = self.lock_state();
        // Skip the write transaction (a WAL commit fsync) when the
        // row already records this profile (e.g. stamped at INSERT).
        let current: Option<String> = query_col(
            &state.conn,
            "SELECT profile FROM sessions WHERE id = ?1",
            params![sid],
        )?;
        if current.as_deref() == Some(profile.as_str()) {
            return Ok(());
        }
        state.conn.execute(
            "UPDATE sessions SET profile = ?1 WHERE id = ?2",
            params![profile, sid],
        )?;
        Ok(())
    }

    /// Records the run config (model/effort) for detached resolution;
    /// empty values never overwrite a recorded one.
    pub fn set_run_config(
        &mut self,
        sid: &str,
        model: &str,
        effort: &str,
    ) -> Result<(), StoreError> {
        let state = self.lock_state();
        // Skip the write transaction (a WAL commit fsync) when the
        // row already records these values (e.g. stamped at INSERT);
        // a missing row keeps the old no-op UPDATE behavior.
        let current: Option<(Option<String>, Option<String>)> = state
            .conn
            .query_row(
                "SELECT model, effort FROM sessions WHERE id = ?1",
                params![sid],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((cur_model, cur_effort)) = &current {
            let model_same = model.is_empty() || cur_model.as_deref() == Some(model);
            let effort_same = effort.is_empty() || cur_effort.as_deref() == Some(effort);
            if model_same && effort_same {
                return Ok(());
            }
        }
        state.conn.execute(
            "UPDATE sessions SET model = CASE WHEN ?1 <> '' THEN ?1 ELSE model END, effort = CASE WHEN ?2 <> '' THEN ?2 ELSE effort END WHERE id = ?3",
            params![model, effort, sid],
        )?;
        Ok(())
    }

    /// Records (or clears) the spawn event a session was created by.
    /// The peer path appends its spawn event into the child session and
    /// stamps it back here so the jobs projection can find the child.
    pub(crate) fn set_spawn_event(
        &self,
        sid: &str,
        spawn_event: Option<i64>,
    ) -> Result<(), StoreError> {
        let state = self.lock_state();
        state.conn.execute(
            "UPDATE sessions SET spawn_event = ?1 WHERE id = ?2",
            params![spawn_event, sid],
        )?;
        Ok(())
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
}
