mod suite {
    use crate::kernel::store::{AppendOptions, SessionOptions, Store};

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
    fn store_global_session_reuses_resets_and_skips_dir_lookup() {
        let mut store = Store::open(":memory:").unwrap();
        let g = store.global_session("/tmp/g1").unwrap();
        assert_eq!(g.id, "global");
        assert_eq!(g.cwd, "/tmp/g1");
        assert_eq!(store.global_session("/tmp/other").unwrap().id, "global");
        assert_eq!(store.get_session("global").unwrap().unwrap().cwd, "/tmp/g1");
        // Directory lookup never returns the global session.
        assert!(store.latest_session_for_cwd("/tmp/g1").unwrap().is_none());

        // Appending an event then resetting clears the head and updates cwd.
        store
            .append(
                "global",
                "user",
                r#"{"text":"hi"}"#,
                AppendOptions::default(),
            )
            .unwrap();
        store.flush().unwrap();
        let reset = store.reset_global_session("/tmp/g2").unwrap();
        assert_eq!(reset.id, "global");
        assert_eq!(reset.head, "");
        assert_eq!(reset.cwd, "/tmp/g2");
        assert_eq!(store.head_path("global").unwrap(), Vec::new());

        store.set_session_cwd("global", "/tmp/g3").unwrap();
        assert_eq!(store.get_session("global").unwrap().unwrap().cwd, "/tmp/g3");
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
}
