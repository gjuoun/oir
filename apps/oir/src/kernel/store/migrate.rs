//! Built-in v7 → v2 store migration (OIR-198). Reads the legacy rows
//! after folding any legacy WAL, writes a fresh v2 file next to the
//! target, then atomically renames it over the legacy file and removes
//! stale `-wal`/`-shm`. Any failure drops the temp file, leaves the
//! legacy file untouched and returns a clear error.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::Connection;

use super::StoreError;
use super::migrate_map::{LegacyData, McpRow, V7Event, V7Session, map_rows};
use super::sessions::normalize_recorded_profile;

/// Migrates the legacy v7 file at `path` to v2 in place, recording
/// `profile` on every migrated session row.
pub(super) fn migrate_v7(path: &Path, profile: &str) -> Result<(), StoreError> {
    let tmp = temp_path(path);
    let outcome = run_migration(path, &tmp, profile);
    if outcome.is_err() {
        let _ = remove_aux(&tmp);
        let _ = std::fs::remove_file(&tmp);
    }
    outcome.map_err(|cause| {
        StoreError::Io(std::io::Error::other(format!(
            "legacy store migration v7 -> v2 failed for {}: {cause}",
            path.display()
        )))
    })
}

fn run_migration(path: &Path, tmp: &Path, profile: &str) -> Result<(), String> {
    let profile = normalize_recorded_profile(profile);
    let src = Connection::open(path).map_err(|e| format!("open legacy database: {e}"))?;
    src.execute_batch("PRAGMA busy_timeout = 5000;")
        .map_err(|e| format!("legacy pragma: {e}"))?;
    let busy: i64 = src
        .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| r.get(0))
        .map_err(|e| format!("legacy wal checkpoint: {e}"))?;
    if busy != 0 {
        return Err("legacy wal is busy (another process holds the database)".to_owned());
    }
    let data = read_legacy(&src)?;
    drop(src);
    let mut mapped = map_rows(&data, &profile)?;
    super::migrate_jobs::apply_job_columns(&mut mapped);
    super::migrate_write::write_temp(tmp, &data, &mapped)?;
    std::fs::rename(tmp, path).map_err(|e| format!("replace legacy database: {e}"))?;
    remove_aux(path).map_err(|e| format!("clean stale wal/shm: {e}"))
}

fn temp_path(path: &Path) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let name = path.file_name().map_or_else(
        || "store.db".to_owned(),
        |n| n.to_string_lossy().into_owned(),
    );
    path.with_file_name(format!(
        ".{name}.migrate-{}-{nanos}.tmp",
        std::process::id()
    ))
}

fn remove_aux(path: &Path) -> Result<(), String> {
    for suffix in ["-wal", "-shm"] {
        let aux = PathBuf::from(format!("{}{suffix}", path.display()));
        match std::fs::remove_file(&aux) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", aux.display())),
        }
    }
    Ok(())
}

fn read_legacy(conn: &Connection) -> Result<LegacyData, String> {
    Ok(LegacyData {
        sessions: read_sessions(conn)?,
        events: read_events(conn)?,
        blobs: read_blobs(conn)?,
        projects: read_projects(conn)?,
        mcp: read_mcp(conn)?,
    })
}

fn row_err(what: &str) -> impl Fn(rusqlite::Error) -> String + '_ {
    move |e| format!("read legacy {what}: {e}")
}

fn read_sessions(conn: &Connection) -> Result<Vec<V7Session>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, created_ns, head, cwd, title, parent_session, spawn_event, \
             agent, name, model, effort FROM sessions",
        )
        .map_err(row_err("sessions"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(V7Session {
                id: r.get(0)?,
                created_ns: r.get(1)?,
                head: r.get(2)?,
                cwd: r.get::<_, Option<String>>(3)?.unwrap_or_default(),
                title: r.get::<_, Option<String>>(4)?.unwrap_or_default(),
                parent_session: r.get(5)?,
                spawn_event: r.get(6)?,
                agent: r.get(7)?,
                name: r.get(8)?,
                model: r.get(9)?,
                effort: r.get(10)?,
            })
        })
        .map_err(row_err("sessions"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(row_err("sessions"))
}

fn read_events(conn: &Connection) -> Result<Vec<V7Event>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT id, parent_id, session_id, ts_ns, kind, tokens_in, tokens_out, \
             tainted, payload FROM events",
        )
        .map_err(row_err("events"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(V7Event {
                id: r.get(0)?,
                parent_id: r.get(1)?,
                session_id: r.get(2)?,
                ts_ns: r.get(3)?,
                kind: r.get(4)?,
                tokens_in: r.get::<_, Option<i64>>(5)?.unwrap_or(0),
                tokens_out: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                tainted: r.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0,
                payload: r.get(8)?,
            })
        })
        .map_err(row_err("events"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(row_err("events"))
}

fn read_blobs(conn: &Connection) -> Result<Vec<(String, i64, Vec<u8>)>, String> {
    let mut stmt = conn
        .prepare("SELECT hash, size, data FROM blobs")
        .map_err(row_err("blobs"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(row_err("blobs"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(row_err("blobs"))
}

fn read_projects(conn: &Connection) -> Result<Vec<(String, i64, i64)>, String> {
    let mut stmt = conn
        .prepare("SELECT path, added_ns, removed FROM projects")
        .map_err(row_err("projects"))?;
    let rows = stmt
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .map_err(row_err("projects"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(row_err("projects"))
}

fn read_mcp(conn: &Connection) -> Result<Vec<McpRow>, String> {
    let mut stmt = conn
        .prepare(
            "SELECT server, name, description, schema, fetched_ns, expires_ns, \
             cache_scope, auth_hash FROM mcp_catalog",
        )
        .map_err(row_err("mcp_catalog"))?;
    let rows = stmt
        .query_map([], |r| {
            Ok(McpRow {
                server: r.get(0)?,
                name: r.get(1)?,
                description: r.get(2)?,
                schema: r.get(3)?,
                fetched_ns: r.get(4)?,
                expires_ns: r.get(5)?,
                cache_scope: r.get(6)?,
                auth_hash: r.get(7)?,
            })
        })
        .map_err(row_err("mcp_catalog"))?;
    rows.collect::<Result<Vec<_>, _>>()
        .map_err(row_err("mcp_catalog"))
}
