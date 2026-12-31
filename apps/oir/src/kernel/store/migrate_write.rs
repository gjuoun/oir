//! v7 → v2 migration writer (OIR-198): creates the temp v2 file with
//! the fresh schema, loads the mapped rows plus the shared jobs
//! rebuild in one transaction, then checkpoints so no temp WAL remains.

use std::path::Path;

use rusqlite::{Connection, Transaction, TransactionBehavior, params};

use super::jobs::{REBUILD_INSERT, REBUILD_REPLAY};
use super::migrate_map::{LegacyData, Mapped, MappedEvent, MappedSession};
use super::schema::SCHEMA;

/// Writes the complete migrated v2 database at `tmp`.
pub(super) fn write_temp(tmp: &Path, data: &LegacyData, mapped: &Mapped) -> Result<(), String> {
    let mut dst = Connection::open(tmp).map_err(|e| format!("create temp store: {e}"))?;
    dst.execute_batch(SCHEMA)
        .map_err(|e| format!("temp schema: {e}"))?;
    dst.execute_batch("PRAGMA foreign_keys = OFF;")
        .map_err(|e| format!("temp pragma: {e}"))?;
    {
        let tx = dst
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|e| format!("temp transaction: {e}"))?;
        insert_sessions(&tx, &mapped.sessions)?;
        insert_events(&tx, &mapped.events)?;
        copy_tables(&tx, data)?;
        tx.execute(
            "UPDATE counters SET next_value = ?1 WHERE name = 'event_id'",
            params![mapped.next_event_id],
        )
        .map_err(|e| format!("temp counters: {e}"))?;
        tx.execute(REBUILD_INSERT, [])
            .map_err(|e| format!("temp jobs rebuild: {e}"))?;
        tx.execute(REBUILD_REPLAY, [])
            .map_err(|e| format!("temp jobs replay: {e}"))?;
        tx.commit().map_err(|e| format!("temp commit: {e}"))?;
    }
    let busy: i64 = dst
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .map_err(|e| format!("temp wal checkpoint: {e}"))?;
    if busy != 0 {
        return Err("temp wal stayed busy".to_owned());
    }
    drop(dst);
    Ok(())
}

fn insert_sessions(tx: &Transaction<'_>, sessions: &[MappedSession]) -> Result<(), String> {
    let mut stmt = tx
        .prepare(
            "INSERT INTO sessions(id, created_ns, updated_ns, cwd, title, agent, name, \
             model, effort, parent_session, spawn_event, head, head_seq, seq_leased_until, \
             n_events, tokens_in_total, tokens_out_total, cost_micro_total, root_session, profile) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, \
             ?16, ?17, 0, ?18, ?19)",
        )
        .map_err(|e| format!("insert sessions: {e}"))?;
    for s in sessions {
        stmt.execute(params![
            s.id,
            s.created_ns,
            s.updated_ns,
            s.cwd,
            s.title,
            s.agent,
            s.name,
            s.model,
            s.effort,
            s.parent_session,
            s.spawn_event,
            s.head,
            s.head_seq,
            s.seq_leased_until,
            s.n_events,
            s.tokens_in_total,
            s.tokens_out_total,
            s.root_session,
            s.profile,
        ])
        .map_err(|e| format!("insert session {}: {e}", s.id))?;
    }
    Ok(())
}

fn insert_events(tx: &Transaction<'_>, events: &[MappedEvent]) -> Result<(), String> {
    let mut stmt = tx
        .prepare(
            "INSERT INTO events(id, session_id, seq, parent_id, depth, ts_ns, kind, \
             job_status, job_ref, tokens_in, tokens_out, cost_micro, tainted, payload) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 0, ?12, ?13)",
        )
        .map_err(|e| format!("insert events: {e}"))?;
    for ev in events {
        stmt.execute(params![
            ev.id,
            ev.session_id,
            ev.seq,
            ev.parent_id,
            ev.depth,
            ev.ts_ns,
            ev.kind,
            ev.job_status,
            ev.job_ref,
            ev.tokens_in,
            ev.tokens_out,
            i64::from(ev.tainted),
            ev.payload,
        ])
        .map_err(|e| format!("insert event {}: {e}", ev.id))?;
    }
    Ok(())
}

fn copy_tables(tx: &Transaction<'_>, data: &LegacyData) -> Result<(), String> {
    for (hash, size, blob) in &data.blobs {
        tx.execute(
            "INSERT INTO blobs(hash, size, data) VALUES (?1, ?2, ?3)",
            params![hash, size, blob],
        )
        .map_err(|e| format!("copy blob {hash}: {e}"))?;
    }
    for (path, added_ns, removed) in &data.projects {
        tx.execute(
            "INSERT INTO projects(path, added_ns, removed) VALUES (?1, ?2, ?3)",
            params![path, added_ns, removed],
        )
        .map_err(|e| format!("copy project {path}: {e}"))?;
    }
    for m in &data.mcp {
        tx.execute(
            "INSERT INTO mcp_catalog(server, name, description, schema, fetched_ns, \
             expires_ns, cache_scope, auth_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                m.server,
                m.name,
                m.description,
                m.schema,
                m.fetched_ns,
                m.expires_ns,
                m.cache_scope,
                m.auth_hash,
            ],
        )
        .map_err(|e| format!("copy mcp {}: {e}", m.server))?;
    }
    Ok(())
}
