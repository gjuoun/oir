//! Read-only profile lookups in existing store files (OIR-191):
//! client-side session-profile resolution for
//! continue/steer/queue without opening a full Store.

use rusqlite::OptionalExtension;

/// Read-only profile lookup in an existing store file (OIR-191
/// client-side session-profile resolution for continue/steer/queue):
/// exact then prefix session id, `None` when the db has no such
/// session (or no `profile` column yet).
pub fn session_profile_in_db(db: &std::path::Path, session_id: &str) -> Option<String> {
    let conn = open_readonly(db)?;
    profile_in_conn(&conn, session_id)
}

fn profile_in_conn(conn: &rusqlite::Connection, session_id: &str) -> Option<String> {
    let exact: Option<String> = conn
        .query_row(
            "SELECT profile FROM sessions WHERE id = ?1",
            [session_id],
            |r| r.get::<_, String>(0),
        )
        .optional()
        .ok()?;
    if exact.is_some() {
        return exact;
    }
    let prefix = format!("{session_id}%");
    conn.query_row(
        "SELECT profile FROM sessions WHERE id LIKE ?1 ORDER BY created_ns DESC, id DESC LIMIT 1",
        [prefix],
        |r| r.get::<_, String>(0),
    )
    .optional()
    .ok()?
}

/// Read-only `(profile, created_ns)` of the latest root session for
/// a cwd in an existing store file (cross-profile `-c` resolution).
pub fn latest_profile_for_cwd_in_db(db: &std::path::Path, cwd: &str) -> Option<String> {
    latest_profile_created_in_db(db, cwd).map(|(profile, _)| profile)
}

pub fn latest_profile_created_in_db(db: &std::path::Path, cwd: &str) -> Option<(String, i64)> {
    let conn = open_readonly(db)?;
    conn.query_row(
        "SELECT profile, created_ns FROM sessions WHERE parent_session IS NULL AND cwd = ?1 \
         ORDER BY created_ns DESC, id DESC LIMIT 1",
        [cwd],
        |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)),
    )
    .optional()
    .ok()?
}

fn open_readonly(db: &std::path::Path) -> Option<rusqlite::Connection> {
    if !db.is_file() {
        return None;
    }
    rusqlite::Connection::open_with_flags(db, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()
}
