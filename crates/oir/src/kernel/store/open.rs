use std::path::Path;

use rusqlite::Connection;

use super::schema::SCHEMA;
use super::{Store, StoreError};

impl Store {
    /// Opens (creating) the store at path. Runs the schema DDL and then
    /// migrates PRAGMA user_version up to 7. The per-connection page
    /// cache is kept tiny (-8 = 8 KiB): the daemon shares one Store
    /// across sessions, and a CLI store is single-session anyway. After
    /// migration the per-Store background flusher thread is started.
    pub fn open(path: impl AsRef<Path>) -> Result<Store, StoreError> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000; BEGIN IMMEDIATE;")?;
        let store = Store::from_conn(conn);
        if let Err(err) = store.migrate() {
            let _ = store.lock_conn().execute_batch("ROLLBACK;");
            return Err(err);
        }
        store
            .lock_conn()
            .execute_batch("COMMIT; PRAGMA cache_size = -8;")?;
        store.start_flusher()?;
        Ok(store)
    }

    /// Schema migrations keyed on PRAGMA user_version (called inside an
    /// immediate transaction so concurrent opens serialize cleanly).
    fn migrate(&self) -> Result<(), StoreError> {
        let conn = self.lock_conn();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        if v < 1 {
            conn.execute_batch(
                "ALTER TABLE sessions ADD COLUMN parent_session TEXT;
                 ALTER TABLE sessions ADD COLUMN spawn_event TEXT;
                 ALTER TABLE sessions ADD COLUMN agent TEXT;
                 CREATE INDEX IF NOT EXISTS idx_sessions_parent ON sessions(parent_session);
                 PRAGMA user_version = 1;",
            )?;
        }
        if v < 2 {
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
            conn.execute_batch(
                "ALTER TABLE mcp_catalog ADD COLUMN expires_ns INTEGER NOT NULL DEFAULT 0;
                 ALTER TABLE mcp_catalog ADD COLUMN cache_scope TEXT NOT NULL DEFAULT '';
                 ALTER TABLE mcp_catalog ADD COLUMN auth_hash TEXT NOT NULL DEFAULT '';
                 PRAGMA user_version = 4;",
            )?;
        }
        if v < 5 {
            conn.execute_batch(
                "CREATE INDEX IF NOT EXISTS idx_sessions_cwd_created
                   ON sessions(cwd, created_ns DESC, id DESC);
                 PRAGMA user_version = 5;",
            )?;
        }
        if v < 6 {
            conn.execute_batch(
                "ALTER TABLE sessions ADD COLUMN name TEXT;
                 PRAGMA user_version = 6;",
            )?;
        }
        if v < 7 {
            conn.execute_batch(
                "ALTER TABLE sessions ADD COLUMN model TEXT;
                 ALTER TABLE sessions ADD COLUMN effort TEXT;
                 PRAGMA user_version = 7;",
            )?;
        }
        Ok(())
    }
}
