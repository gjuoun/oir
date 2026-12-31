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
    /// Opens (creating) the store at path under the `default` profile.
    /// See [`Store::open_with_profile`].
    pub fn open(path: impl AsRef<Path>) -> Result<Store, StoreError> {
        Store::open_with_profile(path, "default")
    }

    /// Opens (creating) the store at path under config profile
    /// `profile`. Fresh databases (user_version 0, including :memory:)
    /// run the DDL at user_version 2; a v2 database is reopened; a
    /// legacy v7 database (≤0.0.14) is auto-migrated to v2 in one
    /// atomic temp-file replace, recording `profile` on every migrated
    /// session row (OIR-198); any other version is refused. The
    /// per-Store background flusher thread is started afterwards.
    pub fn open_with_profile(path: impl AsRef<Path>, profile: &str) -> Result<Store, StoreError> {
        let path = path.as_ref();
        let mut conn = Connection::open(path)?;
        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
        let v: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        match v {
            0 => conn.execute_batch(SCHEMA)?,
            2 => conn.execute_batch(REOPEN_PRAGMAS)?,
            7 => {
                drop(conn);
                super::migrate::migrate_v7(path, profile)?;
                conn = Connection::open(path)?;
                conn.execute_batch("PRAGMA busy_timeout = 5000;")?;
                conn.execute_batch(REOPEN_PRAGMAS)?;
            }
            other => {
                return Err(StoreError::Io(std::io::Error::other(format!(
                    "unsupported store user_version {other} (expected 0 fresh, 2 current, or 7 legacy to migrate)"
                ))));
            }
        }
        let store = Store::from_conn(conn);
        store.start_flusher()?;
        Ok(store)
    }
}
