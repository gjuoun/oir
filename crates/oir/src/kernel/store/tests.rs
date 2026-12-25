mod suite {
    use std::path::{Path, PathBuf};
    use std::time::{SystemTime, UNIX_EPOCH};

    use crate::kernel::store::Store;

    mod batch;
    mod blobs;
    mod events;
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
        let timeout: i64 = store
            .lock_conn()
            .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
            .unwrap();
        assert_eq!(timeout, 5000);
        let cache: i64 = store
            .lock_conn()
            .query_row("PRAGMA cache_size", [], |row| row.get(0))
            .unwrap();
        assert!((-64..0).contains(&cache), "cache_size={cache}");
        drop(store);
        remove_db(&path);
    }

    #[test]
    fn store_open_migrates_and_is_idempotent() {
        let path = temp_db("open");
        {
            let store = Store::open(&path).unwrap();
            assert_eq!(user_version(&store), 4);
            let journal: String = store
                .lock_conn()
                .query_row("PRAGMA journal_mode", [], |row| row.get(0))
                .unwrap();
            assert_eq!(journal, "wal");
            let tables = table_names(&store);
            for t in ["sessions", "events", "blobs", "projects", "mcp_catalog"] {
                assert!(
                    tables.iter().any(|n| n == t),
                    "missing table {t}: {tables:?}"
                );
            }
        }
        {
            // Reopening an already-migrated database is a no-op.
            let store = Store::open(&path).unwrap();
            assert_eq!(user_version(&store), 4);
            let tables = table_names(&store);
            assert!(tables.iter().any(|n| n == "blobs"));
        }
        let mem = Store::open(":memory:").unwrap();
        assert_eq!(user_version(&mem), 4);
        assert!(table_names(&mem).iter().any(|n| n == "projects"));
        remove_db(&path);
    }
}
