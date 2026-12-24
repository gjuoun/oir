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
        assert_eq!(s1.len(), 2 + 16 + 8);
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

        // list_sessions omits sub-sessions and orders newest id first.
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
}
