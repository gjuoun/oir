use std::path::Path;

use rusqlite::Connection;

use super::schema::SCHEMA;
use super::{Store, StoreError};

impl Store {
    /// Opens (creating) the store at `path`. Runs the schema DDL and then
    /// migrates `PRAGMA user_version` up to 4.
    pub fn open(path: impl AsRef<Path>) -> Result<Store, StoreError> {
        let conn = Connection::open(path)?;
        // Shared-db concurrency + small per-connection page cache (daemon
        // opens one connection per session; keep each well under 1 MB).
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000; BEGIN IMMEDIATE;")?;
        let store = Store { conn };
        if let Err(err) = store.migrate() {
            let _ = store.conn.execute_batch("ROLLBACK;");
            return Err(err);
        }
        store
            .conn
            .execute_batch("COMMIT; PRAGMA cache_size = -64;")?;
        Ok(store)
    }

    /// Schema migrations keyed on `PRAGMA user_version` (called inside an
    /// immediate transaction so concurrent opens serialize cleanly).
    fn migrate(&self) -> Result<(), StoreError> {
        let conn = &self.conn;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if v < 1 {
            // v1: sub-agent sessions link to the session and event that spawned them
            conn.execute_batch(
                "ALTER TABLE sessions ADD COLUMN parent_session TEXT;
                 ALTER TABLE sessions ADD COLUMN spawn_event TEXT;
                 ALTER TABLE sessions ADD COLUMN agent TEXT;
                 CREATE INDEX IF NOT EXISTS idx_sessions_parent ON sessions(parent_session);
                 PRAGMA user_version = 1;",
            )?;
        }
        if v < 2 {
            // v2: file snapshots (content-addressed) for rewinding the workspace
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS blobs (
                   hash TEXT PRIMARY KEY,
                   size INTEGER NOT NULL,
                   data BLOB NOT NULL
                 );
                 PRAGMA user_version = 2;",
            )?;
        }
        if v < 3 {
            // v3: projects a client added or removed (the rest come from session cwds)
            conn.execute_batch(
                "CREATE TABLE IF NOT EXISTS projects (
                   path     TEXT PRIMARY KEY,
                   added_ns INTEGER NOT NULL,
                   removed  INTEGER NOT NULL DEFAULT 0
                 );
                 PRAGMA user_version = 3;",
            )?;
        }
        if v < 4 {
            // v4: MCP catalog freshness (ttlMs) and cacheScope/auth binding
            conn.execute_batch(
                "ALTER TABLE mcp_catalog ADD COLUMN expires_ns INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE mcp_catalog ADD COLUMN cache_scope TEXT NOT NULL DEFAULT '';
                 ALTER TABLE mcp_catalog ADD COLUMN auth_hash TEXT NOT NULL DEFAULT '';
                 PRAGMA user_version = 4;",
            )?;
        }
        Ok(())
    }
}
