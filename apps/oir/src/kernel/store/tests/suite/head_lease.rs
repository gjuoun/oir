mod suite {
    use rusqlite::params;

    use crate::kernel::store::{AppendOptions, SessionOptions, Store, StoreError};

    fn session(store: &mut Store) -> String {
        store
            .create_session("/tmp/lease", SessionOptions::default())
            .unwrap()
    }

    fn append_ok(store: &mut Store, sid: &str, n: i64) -> crate::kernel::store::Event {
        store
            .append(
                sid,
                "context",
                &format!("{{\"n\":{n}}}"),
                AppendOptions::default(),
            )
            .unwrap()
    }

    #[test]
    fn set_head_prefix_resolves_and_errors_on_missing_session() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = store
            .create_session(
                "/tmp/batch",
                SessionOptions {
                    id: Some("s_alpha1".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let other = store
            .create_session(
                "/tmp/batch",
                SessionOptions {
                    id: Some("s_beta01".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        let e1 = append_ok(&mut store, &sid, 1);
        let e2 = append_ok(&mut store, &sid, 2);
        let foreign = append_ok(&mut store, &other, 9);
        let prefix = "s_al";
        assert_eq!(store.head_path(&sid).unwrap().len(), 2);
        store.set_head(prefix, Some(e1.id)).unwrap();
        let s = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(s.head, Some(e1.id));
        assert_eq!(s.head_seq, e1.seq);
        let hp = store.head_path(prefix).unwrap();
        assert_eq!(hp.iter().map(|e| e.id).collect::<Vec<_>>(), vec![e1.id]);
        assert_eq!(store.path(e2.id).unwrap().len(), 2, "old branch untouched");
        store.set_head(prefix, None).unwrap();
        let s = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(s.head, None);
        assert_eq!(s.head_seq, 0);
        assert_eq!(store.head_path(&sid).unwrap().len(), 0);
        let root = append_ok(&mut store, &sid, 3);
        assert_eq!(root.parent_id, None);
        assert_eq!(root.depth, 0);
        assert!(matches!(
            store.set_head("s_nope", None),
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.set_head("s_nope", Some(e1.id)),
            Err(StoreError::NotFound)
        ));
        assert!(matches!(
            store.set_head(prefix, Some(foreign.id)),
            Err(StoreError::NotInSession)
        ));
    }

    #[test]
    fn seq_lease_renewal_high_water_matches_db() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = session(&mut store);
        let leased = |store: &Store| -> i64 {
            store
                .lock_conn()
                .query_row(
                    "SELECT seq_leased_until FROM sessions WHERE id = ?1",
                    params![sid],
                    |r| r.get(0),
                )
                .unwrap()
        };
        let mem =
            |store: &Store| -> i64 { store.lock_state().sessions.get(&sid).unwrap().leased_until };
        for i in 1..=300 {
            let ev = append_ok(&mut store, &sid, i);
            assert_eq!(ev.seq, i);
        }
        store.flush().unwrap();
        assert_eq!(leased(&store), 512, "one renewal past the first block");
        assert_eq!(mem(&store), 512, "memory high-water matches DB");
        for i in 301..=512 {
            let ev = append_ok(&mut store, &sid, i);
            assert_eq!(ev.seq, i);
        }
        store.flush().unwrap();
        assert_eq!(leased(&store), 768, "renewed once block 512 is used");
        assert_eq!(mem(&store), 768, "memory high-water matches DB");
    }
}
