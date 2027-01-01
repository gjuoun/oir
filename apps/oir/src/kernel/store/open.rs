use std::path::Path;

use rusqlite::Connection;

use super::schema::SCHEMA;
use super::template::Published;
use super::types::{AppendOptions, SessionOptions};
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

    /// Opens (creating) the store at path under config profile `profile`. A
    /// fresh file database is materialized from the pre-built v2 schema
    /// image (same schema/user_version/WAL header) and keeps its first txn
    /// open, so the first flush still commits the first writes in one
    /// transaction; a target that appeared before the no-replace publish
    /// (Published::AlreadyExists: existing empty file, concurrent opener,
    /// symlink) falls through to the normal open path with the target
    /// untouched; :memory: (and a non-image user_version 0 file) runs the
    /// DDL batch at user_version 2 the same way; v2 reopens; legacy v7
    /// (≤0.0.14) auto-migrates to v2 in one atomic temp-file replace
    /// recording `profile` on every migrated row (OIR-198); other versions
    /// refused. Background flusher starts after.
    pub fn open_with_profile(path: impl AsRef<Path>, profile: &str) -> Result<Store, StoreError> {
        let path = path.as_ref();
        // Fresh file stores skip the DDL batch: write the pre-built empty v2
        // image (schema + counters seed + WAL header), then open it like v2.
        // If the target exists by publish time (AlreadyExists), fall through
        // to the normal open path untouched.
        let mut fresh_file = false;
        if path.as_os_str() != ":memory:"
            && super::template::is_fresh_target(path)
            && super::template::materialize(path)? == Published::Created
        {
            fresh_file = true;
        }

        let mut conn = Connection::open(path)?;

        conn.execute_batch("PRAGMA busy_timeout = 5000;")?;

        let v: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        let (ddl, tail) = SCHEMA.split_once("\nCOMMIT;\n").unwrap_or((SCHEMA, ""));
        match v {
            0 => {
                // Create the fresh store in WAL mode up front (page size
                // first: the WAL switch writes the header): the DDL txn and
                // the first flush commit as WAL frames, so the first flush
                // never pays a rollback-journal commit plus a journal_mode
                // switch (same WAL + synchronous=FULL durability).
                conn.execute_batch("PRAGMA page_size = 16384; PRAGMA journal_mode = WAL;")?;
                conn.execute_batch(ddl)?;
            }
            2 => {
                conn.execute_batch(REOPEN_PRAGMAS)?;
                if fresh_file {
                    // Hold one txn open across the first session INSERT and
                    // the first flush, exactly like the DDL txn did.
                    conn.execute_batch("BEGIN;")?;
                }
            }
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

        let store = Store::from_conn(conn, fresh_file || (v == 0 && !tail.is_empty()));

        store.start_flusher()?;

        Ok(store)
    }
}

/// Warms the process-global SQLite first-touch cost (dyld lazy binding,
/// sqlite3_initialize, code-page faults) so the first real store open
/// on the daemon request path does not pay it serially. Rehearses the
/// real cold path on a throwaway in-memory store: full DDL, session
/// INSERT, event append + flush transaction, path reads. The store is
/// dropped (nothing retained). Best-effort: all errors ignored.
pub(crate) fn warmup() {
    if let Ok(mut store) = Store::open(":memory:")
        && let Ok(sid) = store.create_session("", SessionOptions::default())
    {
        let _ = store.append(&sid, "user", "{\"text\":\"x\"}", AppendOptions::default());
        let _ = store.flush();
        let _ = store.get_session(&sid);
        let _ = store.head_path(&sid);
    }
}
