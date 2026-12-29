mod suite {
    use crate::kernel::store::{SessionOptions, Store};

    #[test]
    fn store_sessions_create_get_list_title() {
        let mut store = Store::open(":memory:").unwrap();
        let s1 = store
            .create_session("/tmp/a", SessionOptions::default())
            .unwrap();
        let s2 = store
            .create_session("/tmp/a", SessionOptions::default())
            .unwrap();
        assert!(s1.starts_with("s_"));
        assert_eq!(s1.len(), 8);
        assert!(
            s1[2..]
                .chars()
                .all(|c| c.is_ascii_digit() || c.is_ascii_lowercase())
        );
        assert_ne!(s1, s2);

        let child = store
            .create_session(
                "/tmp/a",
                SessionOptions {
                    parent_session: s1.clone(),
                    ..Default::default()
                },
            )
            .unwrap();
        let sub = store.get_session(&child).unwrap().unwrap();
        assert_eq!(sub.parent_session, s1);

        let got = store.get_session(&s1).unwrap().unwrap();
        assert_eq!(got.id, s1);
        assert_eq!(got.cwd, "/tmp/a");
        assert_eq!(got.n_events, 0);
        assert_eq!(got.head, "");
        assert_eq!(got.title, "");

        // Prefix lookup (long enough to be unambiguous).
        let by_prefix = store.get_session(&s1[..s1.len() - 1]).unwrap().unwrap();
        assert_eq!(by_prefix.id, s1);
        assert!(store.get_session("").unwrap().is_none());
        assert!(store.get_session("no_such").unwrap().is_none());

        // list_sessions omits sub-sessions and orders newest created first.
        let listed = store.list_sessions(10).unwrap();
        let ids: Vec<&str> = listed.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, vec![s2.as_str(), s1.as_str()]);

        assert!(store.set_title(&s1, "first prompt").unwrap());
        assert!(!store.set_title(&s1, "second prompt").unwrap());
        assert_eq!(
            store.get_session(&s1).unwrap().unwrap().title,
            "first prompt"
        );

        // Explicit id is kept as-is.
        let imported = store
            .create_session(
                "/tmp/b",
                SessionOptions {
                    id: Some("s_imported".into()),
                    title: "Imported".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(imported, "s_imported");
        let got = store.get_session("s_imported").unwrap().unwrap();
        assert_eq!(got.title, "Imported");
        assert_eq!(got.cwd, "/tmp/b");
    }

    #[test]
    fn store_latest_session_for_cwd_uses_sql_and_index() {
        let mut store = Store::open(":memory:").unwrap();
        let older = store
            .create_session(
                "/tmp/a",
                SessionOptions {
                    id: Some("s_older".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let newer = store
            .create_session(
                "/tmp/a",
                SessionOptions {
                    id: Some("s_newer".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let _child = store
            .create_session(
                "/tmp/a",
                SessionOptions {
                    id: Some("s_child".into()),
                    parent_session: newer.clone(),
                    ..Default::default()
                },
            )
            .unwrap();
        let _other = store
            .create_session(
                "/tmp/b",
                SessionOptions {
                    id: Some("s_other".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        // A newer type: oir peer session (agent peer:<name>) must not
        // become the directory's latest session for -c.
        let _peer = store
            .create_session(
                "/tmp/a",
                SessionOptions {
                    id: Some("s_peer0".into()),
                    agent: "peer:deep".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(
            store.latest_session_for_cwd("/tmp/a").unwrap().unwrap().id,
            newer
        );
        assert_eq!(
            store.latest_session_for_cwd("/tmp/b").unwrap().unwrap().id,
            "s_other"
        );
        assert!(store.latest_session_for_cwd("/tmp/none").unwrap().is_none());
        assert_ne!(older, newer);

        let conn = store.lock_conn();
        let mut stmt = conn
            .prepare(
                "EXPLAIN QUERY PLAN SELECT id FROM sessions \
                 WHERE parent_session IS NULL AND cwd = ?1 \
                 AND COALESCE(agent, '') NOT LIKE 'peer:%' \
                 ORDER BY created_ns DESC, id DESC LIMIT 1",
            )
            .unwrap();
        let details: Vec<String> = stmt
            .query_map(["/tmp/a"], |row| row.get::<_, String>(3))
            .unwrap()
            .map(|row| row.unwrap())
            .collect();
        assert!(
            details
                .iter()
                .any(|d| d.contains("idx_sessions_cwd_created")),
            "plan: {details:?}"
        );
    }

    #[test]
    fn store_session_ids_stay_unique() {
        let mut store = Store::open(":memory:").unwrap();
        let ids: std::collections::HashSet<String> = (0..500)
            .map(|_| {
                store
                    .create_session("/tmp/u", SessionOptions::default())
                    .unwrap()
            })
            .collect();
        assert_eq!(ids.len(), 500);
    }

    #[test]
    fn store_get_session_prefix_prefers_newest_created() {
        let mut store = Store::open(":memory:").unwrap();
        for id in ["s_pref_a", "s_pref_b"] {
            store
                .create_session(
                    "/tmp/p",
                    SessionOptions {
                        id: Some(id.into()),
                        ..Default::default()
                    },
                )
                .unwrap();
        }
        assert_eq!(
            store.get_session("s_pref_").unwrap().unwrap().id,
            "s_pref_b"
        );
    }

    #[test]
    fn store_session_name_roundtrip() {
        let mut store = Store::open(":memory:").unwrap();
        let named = store
            .create_session(
                "/tmp/a",
                SessionOptions {
                    name: "w1-qa".to_owned(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert_eq!(store.get_session(&named).unwrap().unwrap().name, "w1-qa");
        let plain = store
            .create_session("/tmp/a", SessionOptions::default())
            .unwrap();
        assert_eq!(store.get_session(&plain).unwrap().unwrap().name, "");
        drop(store);
        // Old v5 database: hand-built sessions table at user_version 5
        // opens and migrates to 6 with an empty name.
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db =
            std::env::temp_dir().join(format!("oir_store_v5_{}_{nanos}.db", std::process::id()));
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch(
                "CREATE TABLE sessions (id TEXT PRIMARY KEY, created_ns INTEGER NOT NULL, head TEXT, cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', parent_session TEXT, spawn_event TEXT, agent TEXT);
                 INSERT INTO sessions(id, created_ns, cwd) VALUES ('s_old1', 1, '/tmp/a');
                 PRAGMA user_version = 5;",
            )
            .unwrap();
        }
        let store = Store::open(&db).unwrap();
        let old = store.get_session("s_old1").unwrap().unwrap();
        assert_eq!(old.name, "");
        drop(store);
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(format!("{}-wal", db.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db.display()));
    }
    #[test]
    fn store_run_config_roundtrip_and_v6_migration() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = store
            .create_session(
                "/tmp/a",
                SessionOptions {
                    model: "m/one".into(),
                    effort: "high".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        let got = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(got.model, "m/one");
        assert_eq!(got.effort, "high");
        store.set_run_config(&sid, "m/two", "").unwrap();
        let got = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(got.model, "m/two");
        assert_eq!(got.effort, "high", "empty never overwrites");
        store.set_run_config(&sid, "", "low").unwrap();
        let got = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(got.model, "m/two");
        assert_eq!(got.effort, "low");
        drop(store);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let db =
            std::env::temp_dir().join(format!("oir_store_v6_{}_{nanos}.db", std::process::id()));
        {
            let conn = rusqlite::Connection::open(&db).unwrap();
            conn.execute_batch("CREATE TABLE sessions (id TEXT PRIMARY KEY, created_ns INTEGER NOT NULL, head TEXT, cwd TEXT NOT NULL, title TEXT NOT NULL DEFAULT '', parent_session TEXT, spawn_event TEXT, agent TEXT, name TEXT); INSERT INTO sessions(id, created_ns, cwd, name) VALUES ('s_v6row', 1, '/tmp/a', 'n'); PRAGMA user_version = 6;").unwrap();
        }
        let store = Store::open(&db).unwrap();
        let v: i64 = store
            .lock_conn()
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(v, 7);
        let old = store.get_session("s_v6row").unwrap().unwrap();
        assert_eq!(old.model, "");
        assert_eq!(old.effort, "");
        drop(store);
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(format!("{}-wal", db.display()));
        let _ = std::fs::remove_file(format!("{}-shm", db.display()));
    }
}
