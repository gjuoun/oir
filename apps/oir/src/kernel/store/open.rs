use std::path::Path;

use rusqlite::Connection;

use super::schema::SCHEMA;
use super::{Store, StoreError};

/// Per-connection pragmas re-applied on reopen (page_size and
/// application_id are file-level and only meaningful at creation).
const REOPEN_PRAGMAS: &str = "PRAGMA journal_mode = WAL;
PRAGMA synchronous = FULL;
PRAGMA foreign_keys = ON;
PRAGMA temp_store = MEMORY;
PRAGMA cache_size = -16000;
PRAGMA mmap_size = 268435456;
PRAGMA journal_size_limit = 16777216;
PRAGMA wal_autocheckpoint = 1000;
PRAGMA busy_timeout = 5000;";

impl Store {
    /// Opens (creating) the store at path. Fresh databases
    /// (user_version 0, including :memory:) run the DDL at
    /// user_version 2; reopening a v2 database skips it; any other
    /// version is a legacy database and is refused (pre-release: no
    /// migration path, OIR-191). The per-Store background flusher
    /// thread is started afterwards.
    pub fn open(path: impl AsRef<Path>) -> Result<Store, StoreError> {
        let conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        match v {
            0 => conn.execute_batch(SCHEMA)?,
            2 => conn.execute_batch(REOPEN_PRAGMAS)?,
            other => {
                return Err(StoreError::Io(std::io::Error::other(format!(
                    "unsupported store user_version {other} (expected 0 fresh or 2); refusing legacy database"
                ))));
            }
        }
        let store = Store::from_conn(conn);
        store.start_flusher()?;
        Ok(store)
    }
}
