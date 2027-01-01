mod suite {
    use crate::kernel::store::{AppendOptions, SessionOptions, Store, StoreError};
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};
    mod batch;
    mod events;
    mod history;
    mod hub_history;
    mod jobs;
    mod leases;
    mod migrate;
    mod migrate_fixture;
    mod schema_image;
    mod sessions;
    mod template;
    fn suite_root(store: &mut Store) -> Result<String, StoreError> {
        store.create_session("/tmp/hub", SessionOptions::default())
    }
    fn suite_child(
        store: &mut Store,
        parent: &str,
        spawn: i64,
        agent: &str,
        name: &str,
    ) -> Result<String, StoreError> {
        store.create_session(
            "/tmp/hub",
            SessionOptions {
                parent_session: parent.to_owned(),
                spawn_event: Some(spawn),
                agent: agent.to_owned(),
                name: name.to_owned(),
                ..SessionOptions::default()
            },
        )
    }
    fn suite_status(status: &str) -> AppendOptions {
        AppendOptions {
            job_status: Some(status.to_owned()),
            ..AppendOptions::default()
        }
    }
    fn suite_report(
        store: &mut Store,
        sid: &str,
        spawn: i64,
        status: &str,
    ) -> crate::kernel::store::Event {
        let opts = AppendOptions {
            job_status: Some(status.to_owned()),
            job_ref: Some(spawn),
            ..Default::default()
        };
        store.append(sid, "context", "{}", opts).unwrap()
    }
    fn suite_append_ok(store: &mut Store, sid: &str, n: i64) -> crate::kernel::store::Event {
        let opts = AppendOptions {
            tokens_in: n,
            tokens_out: 1,
            cost_micro: 2,
            ..Default::default()
        };
        store
            .append(sid, "user", &format!("{{\"n\":{n}}}"), opts)
            .unwrap()
    }
    /// Create a session at `cwd` with an explicit id.
    fn named(store: &mut Store, cwd: &str, id: &str) -> String {
        let opts = SessionOptions {
            id: Some(id.into()),
            ..Default::default()
        };
        store.create_session(cwd, opts).unwrap()
    }
    /// Create a child session at `cwd` linked to `parent`.
    fn parented(store: &mut Store, cwd: &str, parent: &str) -> String {
        let opts = SessionOptions {
            parent_session: parent.to_owned(),
            ..Default::default()
        };
        store.create_session(cwd, opts).unwrap()
    }
    fn temp_db(name: &str) -> PathBuf {
        let __c1 = SystemTime::now().duration_since(UNIX_EPOCH);
        let nanos = __c1.unwrap().as_nanos();
        let file = format!("oir_store_{name}_{}_{nanos}.db", std::process::id());
        std::env::temp_dir().join(file)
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
        let sql = format!("PRAGMA {name}");
        store
            .lock_conn()
            .query_row(&sql, [], |row| row.get(0))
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
    fn table_cols(store: &Store, table: &str) -> Vec<String> {
        let conn = store.lock_conn();
        let sql = format!("SELECT name FROM pragma_table_info('{table}')");
        let mut stmt = conn.prepare(&sql).unwrap();
        let rows = stmt.query_map([], |row| row.get::<_, String>(0)).unwrap();
        rows.map(|r| r.unwrap()).collect()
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
                let __a = tables.iter().any(|n| n == tname);
                assert!(__a, "missing table {tname}: {tables:?}");
            }
            // sessions: no status column, has lease/aggregate/root columns.
            let cols = table_cols(&store, "sessions");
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
                let __a = cols.iter().any(|x| x == c);
                assert!(__a, "missing session col {c}: {cols:?}");
            }
            let ev_cols = table_cols(&store, "events");
            let __a = !ev_cols.iter().any(|c| c == "plugin_id");
            assert!(__a, "cols: {ev_cols:?}");
            for c in [
                "seq",
                "depth",
                "job_status",
                "job_ref",
                "cost_micro",
                "tainted",
            ] {
                let __a = ev_cols.iter().any(|x| x == c);
                assert!(__a, "missing event col {c}: {ev_cols:?}");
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
        let path = temp_db("busy_timeout");
        let store = Store::open(&path).unwrap();
        assert_eq!(pragma_i64(&store, "busy_timeout"), 5000);
        assert_eq!(pragma_i64(&store, "cache_size"), -16000);
        assert_eq!(pragma_i64(&store, "synchronous"), 2);
        drop(store);
        remove_db(&path);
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
            let __a = matches!(err, StoreError::Io(_));
            assert!(__a, "user_version {v} must be refused: {err:?}");
            remove_db(&path);
        }
    }
}
