mod suite {
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::kernel::store::{Store, StoreError};

    mod batch;
    mod blobs;
    mod events;
    mod head_lease;
    mod history;
    mod hub_history;
    mod jobs;
    mod jobs_rebuild;
    mod leases;
    mod migrate;
    mod migrate_fixture;
    mod migrate_fixture_rows;
    mod migrate_jobs;
    mod sessions;

    fn temp_db(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "oir_store_{name}_{}_{nanos}.db",
            std::process::id()
        ))
    }

    fn remove_db(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(format!("{}-wal", path.display()));
        let _ = std::fs::remove_file(format!("{}-shm", path.display()));
    }

    fn user_version(store: &Store) -> i64 {
        store
            .lock_conn()
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    fn pragma_i64(store: &Store, name: &str) -> i64 {
        store
            .lock_conn()
            .query_row(&format!("PRAGMA {name}"), [], |row| row.get(0))
            .unwrap()
    }

    fn table_names(store: &Store) -> Vec<String> {
        let conn = store.lock_conn();
        let mut stmt = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap();
        let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
        rows.map(|row| row.unwrap()).collect()
    }

    #[test]
    fn store_busy_timeout_is_5000() {
        let path = temp_db("busy_timeout");
        let store = Store::open(&path).unwrap();
        assert_eq!(pragma_i64(&store, "busy_timeout"), 5000);
        assert_eq!(pragma_i64(&store, "cache_size"), -16000);
        assert_eq!(pragma_i64(&store, "synchronous"), 2);
        drop(store);
        remove_db(&path);
    }

    #[test]
    fn store_open_fresh_and_reopen() {
        let path = temp_db("open");
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(user_version(&store), 2);
            assert_eq!(pragma_i64(&store, "page_size"), 16384);
            assert_eq!(pragma_i64(&store, "application_id"), 18630);
            let journal: String = store
                .lock_conn()
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .unwrap();
            assert_eq!(journal, "wal");
            let tables = table_names(&store);
            for tname in [
                "sessions",
                "events",
                "blobs",
                "projects",
                "mcp_catalog",
                "counters",
                "jobs",
            ] {
                assert!(
                    tables.iter().any(|n| n == tname),
                    "missing table {tname}: {tables:?}"
                );
            }
            // sessions: no status column, has lease/aggregate/root columns.
            let cols: Vec<String> = {
                let conn = store.lock_conn();
                let mut stmt = conn
                    .prepare("SELECT name FROM pragma_table_info('sessions')")
                    .unwrap();
                let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
                rows.map(|r| r.unwrap()).collect()
            };
            assert!(!cols.iter().any(|c| c == "status"), "cols: {cols:?}");
            for c in [
                "head_seq",
                "seq_leased_until",
                "n_events",
                "tokens_in_total",
                "tokens_out_total",
                "cost_micro_total",
                "root_session",
                "profile",
            ] {
                assert!(
                    cols.iter().any(|x| x == c),
                    "missing session col {c}: {cols:?}"
                );
            }
            let ev_cols: Vec<String> = {
                let conn = store.lock_conn();
                let mut stmt = conn
                    .prepare("SELECT name FROM pragma_table_info('events')")
                    .unwrap();
                let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
                rows.map(|r| r.unwrap()).collect()
            };
            assert!(
                !ev_cols.iter().any(|c| c == "plugin_id"),
                "cols: {ev_cols:?}"
            );
            for c in [
                "seq",
                "depth",
                "job_status",
                "job_ref",
                "cost_micro",
                "tainted",
            ] {
                assert!(
                    ev_cols.iter().any(|x| x == c),
                    "missing event col {c}: {ev_cols:?}"
                );
            }
            let seed: i64 = store
                .lock_conn()
                .query_row(
                    "SELECT next_value FROM counters WHERE name = 'event_id'",
                    [],
                    |row| row.get(0),
                )
                .unwrap();
            assert!(seed >= 4097, "first lease block reserved, seed={seed}");
        }
        {
            // Reopening a v2 database skips DDL and keeps version 2.
            let store = Store::open(&path).unwrap();
            assert_eq!(user_version(&store), 2);
            assert!(table_names(&store).iter().any(|n| n == "counters"));
        }
        let mem = Store::open(":memory:").unwrap();
        assert_eq!(user_version(&mem), 2);
        assert_eq!(pragma_i64(&mem, "page_size"), 16384);
        assert!(table_names(&mem).iter().any(|n| n == "projects"));
        remove_db(&path);
    }

    #[test]
    fn store_open_rejects_legacy_database() {
        for v in [1_i64, 3, 5, 6, 8, 99] {
            let path = temp_db(&format!("legacy{v}"));
            {
                let conn = rusqlite::Connection::open(&path).unwrap();
                conn.execute_batch(&format!(
                    "CREATE TABLE sessions (id TEXT PRIMARY KEY, created_ns INTEGER NOT NULL, head TEXT, cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '');
                     PRAGMA user_version = {v};"
                ))
                .unwrap();
            }
            let err = Store::open(&path).unwrap_err();
            assert!(
                matches!(err, StoreError::Io(_)),
                "user_version {v} must be refused: {err:?}"
            );
            remove_db(&path);
        }
    }
}
