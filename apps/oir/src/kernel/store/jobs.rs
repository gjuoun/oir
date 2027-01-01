//! Jobs projection maintenance (OIR-188 Step 3): one row per spawn/job
//! event, updated in the flush transaction from pending rows so the
//! log and its projection commit together and rebuild exactly.

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::Store;
use super::StoreError;
use super::batch::PendingEvent;
use super::types::JobInfo;

/// Spawn-event kinds that open a jobs row.
const SPAWN_KINDS: [&str; 3] = ["agent_spawn", "peer_spawn", "bash_job"];

/// Terminal statuses: exactly these write `ended_ns`.
fn is_terminal(status: &str) -> bool {
    matches!(
        status,
        "done" | "error" | "timeout" | "killed" | "cancelled"
    )
}

fn ended_for(status: &str, ts_ns: i64) -> Option<i64> {
    if is_terminal(status) {
        Some(ts_ns)
    } else {
        None
    }
}

/// Child session row fronts: (id, parent, root, agent, name).
type ChildRow = (
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
);

fn child_row(tx: &Connection, spawn_event_id: i64) -> Result<Option<ChildRow>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT id, parent_session, root_session, agent, name FROM sessions \
             WHERE spawn_event = ?1",
            params![spawn_event_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
        )
        .optional()?)
}

fn insert_spawn(tx: &Connection, p: &PendingEvent) -> Result<(), StoreError> {
    let ev = &p.ev;
    let child = child_row(tx, ev.id)?;
    let (session_id, parent, agent, name, n_events) =
        if let Some((cid, cparent, _, cagent, cname)) = &child {
            let __c1 = cparent.as_deref().filter(|s| !s.is_empty());
            let parent = __c1.unwrap_or(ev.session_id.as_str()).to_owned();
            let n_events: i64 = tx.query_row(
                "SELECT n_events FROM sessions WHERE id = ?1",
                params![cid],
                |r| r.get(0),
            )?;
            (
                Some(cid.clone()),
                parent,
                cagent.clone().unwrap_or_default(),
                cname.clone().unwrap_or_default(),
                n_events,
            )
        } else {
            let agent = if ev.kind == "bash_job" {
                "bash".to_owned()
            } else {
                p.job_name.clone()
            };
            (None, ev.session_id.clone(), agent, p.job_name.clone(), 1)
        };
    let root_session: Option<String> = tx
        .query_row(
            "SELECT root_session FROM sessions WHERE id = ?1",
            params![parent],
            |r| r.get(0),
        )
        .optional()?;
    let root_session = match (root_session, &child) {
        (Some(root), _) => root,
        (None, Some((_, _, root, _, _))) => root.clone(),
        (None, None) => parent.clone(),
    };
    let __c1 = ev.job_status.clone();
    let status = __c1.unwrap_or_else(|| "running".to_owned());
    let ended_ns = ended_for(&status, ev.ts_ns);
    tx.execute(
        "INSERT INTO jobs(spawn_event_id, root_session, parent_session, session_id, kind, \
         agent, name, status, created_ns, updated_ns, ended_ns, n_events) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11)",
        params![
            ev.id,
            root_session,
            parent,
            session_id,
            ev.kind,
            agent,
            name,
            status,
            ev.ts_ns,
            ended_ns,
            n_events
        ],
    )?;
    Ok(())
}

/// True when `p` opens or updates a `jobs` row (spawn kind or `job_ref`).
pub(super) fn is_job_event(p: &PendingEvent) -> bool {
    SPAWN_KINDS.contains(&p.ev.kind.as_str()) || p.ev.job_ref.is_some()
}

/// Maintains `jobs` inside the flush transaction, after the event
/// inserts and session aggregate updates. Pre-existing job rows of
/// touched sessions bump first; spawn inserts and `job_ref` status
/// updates then replay in append order, so a same-batch spawn+report
/// hits its row and a newborn child's starting `n_events` already
/// counts this batch via the session aggregate just written.
pub(super) fn apply_jobs(tx: &Connection, pending: &[PendingEvent]) -> Result<(), StoreError> {
    let mut touched: Vec<(String, i64, i64)> = Vec::new();
    for p in pending {
        match touched
            .iter_mut()
            .find(|(sid, _, _)| *sid == p.ev.session_id)
        {
            Some((_, n, upd)) => {
                *n += 1;
                *upd = (*upd).max(p.ev.ts_ns);
            }
            None => touched.push((p.ev.session_id.clone(), 1, p.ev.ts_ns)),
        }
    }
    for (sid, n, upd) in &touched {
        tx.execute(
            "UPDATE jobs SET n_events = n_events + ?1, updated_ns = MAX(updated_ns, ?2) \
             WHERE session_id = ?3",
            params![n, upd, sid],
        )?;
    }
    for p in pending {
        let ev = &p.ev;
        if SPAWN_KINDS.contains(&ev.kind.as_str()) {
            insert_spawn(tx, p)?;
        }
        if let Some(job_ref) = ev.job_ref {
            tx.execute(
                "UPDATE jobs SET status = COALESCE(?1, status), updated_ns = ?2, \
                 ended_ns = CASE WHEN ?1 IN ('done','error','timeout','killed','cancelled') \
                                 THEN ?2 WHEN ?1 IS NULL THEN ended_ns END \
                 WHERE spawn_event_id = ?3",
                params![ev.job_status.as_deref(), ev.ts_ns, job_ref],
            )?;
        }
    }
    Ok(())
}

pub(super) const REBUILD_INSERT: &str = "INSERT INTO jobs(spawn_event_id, root_session, parent_session, \
    session_id, kind, agent, name, status, created_ns, updated_ns, ended_ns, n_events) \
    SELECT e.id, \
      (SELECT root_session FROM sessions \
       WHERE id = COALESCE(NULLIF(child.parent_session, ''), e.session_id)), \
      COALESCE(NULLIF(child.parent_session, ''), e.session_id), \
      child.id, e.kind, \
      CASE WHEN child.id IS NOT NULL THEN COALESCE(child.agent, '') \
           WHEN e.kind = 'bash_job' THEN 'bash' ELSE '' END, \
      CASE WHEN child.id IS NOT NULL THEN COALESCE(child.name, '') \
          WHEN e.kind = 'bash_job' THEN \
            CASE WHEN json_valid(e.payload) THEN \
              COALESCE(CASE WHEN json_type(e.payload, '$.command') = 'text' THEN \
                rtrim(CASE WHEN instr(json_extract(e.payload, '$.command'), char(10)) > 0 \
                           THEN substr(json_extract(e.payload, '$.command'), 1, \
                              instr(json_extract(e.payload, '$.command'), char(10)) - 1) \
                           ELSE json_extract(e.payload, '$.command') END, char(13)) \
              ELSE '' END, '') \
            ELSE '' END \
          ELSE '' END, \
      COALESCE(e.job_status, 'running'), e.ts_ns, e.ts_ns, \
      CASE WHEN e.job_status IN ('done','error','timeout','killed','cancelled') \
           THEN e.ts_ns END, \
      CASE WHEN child.id IS NULL THEN 1 \
           ELSE COALESCE((SELECT n_events FROM sessions WHERE id = child.id), 0) END \
    FROM events e LEFT JOIN sessions child ON child.spawn_event = e.id \
    WHERE e.kind IN ('agent_spawn', 'peer_spawn', 'bash_job')";

pub(super) const REBUILD_REPLAY: &str = "UPDATE jobs SET \
    status = COALESCE((SELECT job_status FROM events WHERE job_ref = jobs.spawn_event_id \
                        AND job_status IS NOT NULL ORDER BY id DESC LIMIT 1), status), \
    updated_ns = COALESCE((SELECT ts_ns FROM events WHERE job_ref = jobs.spawn_event_id \
                        ORDER BY id DESC LIMIT 1), updated_ns), \
    ended_ns = CASE WHEN (SELECT job_status FROM events WHERE job_ref = jobs.spawn_event_id \
                        AND job_status IS NOT NULL ORDER BY id DESC LIMIT 1) IS NULL \
                    THEN ended_ns \
                    WHEN (SELECT job_status FROM events WHERE job_ref = jobs.spawn_event_id \
                        AND job_status IS NOT NULL ORDER BY id DESC LIMIT 1) \
                        IN ('done','error','timeout','killed','cancelled') \
                    THEN (SELECT ts_ns FROM events WHERE job_ref = jobs.spawn_event_id \
                        AND job_status IS NOT NULL ORDER BY id DESC LIMIT 1) \
                    ELSE NULL END \
    WHERE EXISTS (SELECT 1 FROM events WHERE job_ref = jobs.spawn_event_id)";

fn read_job(row: &rusqlite::Row<'_>) -> rusqlite::Result<JobInfo> {
    Ok(JobInfo {
        spawn_event_id: row.get(0)?,
        session_id: row.get(1)?,
        parent_session: row.get(2)?,
        root_session: row.get(3)?,
        kind: row.get(4)?,
        agent: row.get(5)?,
        name: row.get(6)?,
        status: row.get(7)?,
        created_ns: row.get(8)?,
        updated_ns: row.get(9)?,
        ended_ns: row.get(10)?,
        n_events: row.get(11)?,
    })
}

impl Store {
    /// All jobs under one root session, in creation order
    /// (`idx_jobs_root`). Flushes pending appends first so unflushed
    /// spawns/statuses are visible like every other read.
    pub fn jobs_for_root(&self, root_sid: &str) -> Result<Vec<JobInfo>, StoreError> {
        let mut state = self.lock_state();
        state.flush_locked()?;
        let mut stmt = state.conn.prepare(
            "SELECT spawn_event_id, session_id, parent_session, root_session, kind, agent, \
             name, status, created_ns, updated_ns, ended_ns, n_events FROM jobs \
             WHERE root_session = ?1 ORDER BY created_ns, spawn_event_id",
        )?;
        let out = stmt
            .query_map(params![root_sid], read_job)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(out)
    }

    /// Rebuilds the whole `jobs` projection from the event log in one
    /// IMMEDIATE transaction: delete all rows, re-insert from
    /// spawn-kind events joined to their child sessions, then replay
    /// each spawn's latest `job_ref` event for status/updated/ended.
    #[allow(dead_code)]
    pub(crate) fn rebuild_jobs(&self) -> Result<(), StoreError> {
        let mut state = self.lock_state();
        state.flush_locked()?;
        state.has_jobs = true;
        let tx = state
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM jobs", [])?;
        tx.execute(REBUILD_INSERT, [])?;
        tx.execute(REBUILD_REPLAY, [])?;
        tx.commit()?;
        Ok(())
    }
}
