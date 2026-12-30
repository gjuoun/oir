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
                "user",
                &format!("{{\"n\":{n}}}"),
                AppendOptions {
                    tokens_in: n,
                    tokens_out: 1,
                    cost_micro: 2,
                    ..Default::default()
                },
            )
            .unwrap()
    }

    #[test]
    fn seq_lease_renewal_past_256_never_reuses() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = session(&mut store);
        let mut seqs = Vec::new();
        let mut ids = Vec::new();
        for i in 1..=300 {
            let ev = append_ok(&mut store, &sid, i);
            seqs.push(ev.seq);
            ids.push(ev.id);
        }
        assert_eq!(seqs, (1..=300).collect::<Vec<_>>());
        assert!(ids.windows(2).all(|w| w[1] > w[0]), "ids monotonic");
        store.flush().unwrap();
        let leased: i64 = store
            .lock_conn()
            .query_row(
                "SELECT seq_leased_until FROM sessions WHERE id = ?1",
                params![sid],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(leased, 512, "one renewal past the first 256 block");
        assert_eq!(store.get_session(&sid).unwrap().unwrap().n_events, 300);
    }

    #[test]
    fn id_lease_renewal_past_4096() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = session(&mut store);
        let mut last = 0;
        for i in 1..=4100 {
            let ev = store
                .append(
                    &sid,
                    "user",
                    &format!("{{\"n\":{i}}}"),
                    AppendOptions::default(),
                )
                .unwrap();
            assert!(ev.id > last, "id monotonic at {i}");
            assert_eq!(ev.seq, i);
            last = ev.id;
        }
        store.flush().unwrap();
        let next: i64 = store
            .lock_conn()
            .query_row(
                "SELECT next_value FROM counters WHERE name = 'event_id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(next, 8193, "two 4096 blocks leased");
        let count: i64 = store
            .lock_conn()
            .query_row("SELECT COUNT(*) FROM events", [], |r| r.get(0))
            .unwrap();
        assert_eq!(count, 4100);
    }

    #[test]
    fn reopen_no_reuse_of_id_or_seq() {
        let path = super::super::temp_db("lease_reopen");
        let (sid, old_ids, old_seqs) = {
            let mut store = Store::open(&path).unwrap();
            let sid = session(&mut store);
            let mut ids = Vec::new();
            let mut seqs = Vec::new();
            for i in 1..=3 {
                let ev = append_ok(&mut store, &sid, i);
                ids.push(ev.id);
                seqs.push(ev.seq);
            }
            store.flush().unwrap();
            (sid, ids, seqs)
        };
        let mut store = Store::open(&path).unwrap();
        let ev = append_ok(&mut store, &sid, 99);
        assert!(!old_ids.contains(&ev.id), "id {} reused", ev.id);
        assert!(!old_seqs.contains(&ev.seq), "seq {} reused", ev.seq);
        assert_eq!(ev.seq, 257, "reopen starts past durable lease 256");
        assert!(ev.id > 4096, "reopen starts past durable counter block");
        assert_eq!(ev.parent_id, Some(old_ids[2]));
        assert_eq!(ev.depth, 3);
        drop(store);
        super::super::remove_db(&path);
    }

    #[test]
    fn flush_aggregates_tokens_cost_head_updated() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = session(&mut store);
        let e1 = append_ok(&mut store, &sid, 10);
        let e2 = append_ok(&mut store, &sid, 20);
        // Overlay before flush.
        let s = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(s.n_events, 2);
        assert_eq!(s.tokens_in_total, 30);
        assert_eq!(s.head, Some(e2.id));
        store.flush().unwrap();
        let s = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(s.n_events, 2);
        assert_eq!(s.tokens_in_total, 30);
        assert_eq!(s.tokens_out_total, 2);
        assert_eq!(s.cost_micro_total, 4);
        assert_eq!(s.head, Some(e2.id));
        assert_eq!(s.head_seq, e2.seq);
        assert!(s.updated_ns >= e2.ts_ns && s.updated_ns >= e1.ts_ns);
        let (n, ti, to, cost, head, head_seq): (i64, i64, i64, i64, Option<i64>, i64) = store
            .lock_conn()
            .query_row(
                "SELECT n_events, tokens_in_total, tokens_out_total, cost_micro_total, head, head_seq FROM sessions WHERE id = ?1",
                params![sid],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
            )
            .unwrap();
        assert_eq!((n, ti, to, cost), (2, 30, 2, 4));
        assert_eq!(head, Some(e2.id));
        assert_eq!(head_seq, 2);
    }

    #[test]
    fn cursor_seq_pagination_across_flush_boundary() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = session(&mut store);
        for i in 1..=5 {
            append_ok(&mut store, &sid, i);
        }
        let page1 = store.events_after_seq(&sid, 0, 2).unwrap();
        assert_eq!(page1.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![1, 2]);
        store.flush().unwrap();
        let page2 = store.events_after_seq(&sid, 2, 2).unwrap();
        assert_eq!(page2.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![3, 4]);
        let e6 = append_ok(&mut store, &sid, 6);
        let page3 = store.events_after_seq(&sid, 4, 10).unwrap();
        assert_eq!(page3.iter().map(|e| e.seq).collect::<Vec<_>>(), vec![5, 6]);
        assert_eq!(page3[1].id, e6.id, "pending tail merged");
        let all: Vec<i64> = [page1, page2, page3]
            .concat()
            .iter()
            .map(|e| e.seq)
            .collect();
        assert_eq!(all, vec![1, 2, 3, 4, 5, 6], "no dupes/gaps");
    }

    #[test]
    fn cursor_global_id_two_interleaved_sessions() {
        let mut store = Store::open(":memory:").unwrap();
        let a = session(&mut store);
        let b = session(&mut store);
        let mut want_ids = Vec::new();
        let mut want_owners = Vec::new();
        for i in 0..3 {
            want_ids.push(append_ok(&mut store, &a, i).id);
            want_owners.push(a.clone());
            want_ids.push(append_ok(&mut store, &b, i).id);
            want_owners.push(b.clone());
        }
        let page1 = store.events_after_id(0, 4).unwrap();
        assert_eq!(
            page1.iter().map(|e| e.id).collect::<Vec<_>>(),
            want_ids[..4]
        );
        assert_eq!(
            page1
                .iter()
                .map(|e| e.session_id.clone())
                .collect::<Vec<_>>(),
            want_owners[..4]
        );
        store.flush().unwrap();
        let page2 = store.events_after_id(page1[3].id, 10).unwrap();
        assert_eq!(
            page2.iter().map(|e| e.id).collect::<Vec<_>>(),
            want_ids[4..]
        );
        assert_eq!(store.events_after_id(0, 0).unwrap(), Vec::new());
    }

    #[test]
    fn depth_fork_child_continues_parent_depth() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = session(&mut store);
        let e1 = append_ok(&mut store, &sid, 1);
        let e2 = append_ok(&mut store, &sid, 2);
        assert_eq!((e1.depth, e2.depth), (0, 1));
        assert_eq!((e1.seq, e2.seq), (1, 2));
        let child = store
            .create_session(
                "/tmp/lease",
                SessionOptions {
                    parent_session: sid.clone(),
                    head: Some(e2.id),
                    spawn_event: Some(e2.id),
                    ..Default::default()
                },
            )
            .unwrap();
        let got = store.get_session(&child).unwrap().unwrap();
        assert_eq!(got.root_session, sid);
        assert_eq!(got.spawn_event, Some(e2.id));
        // create_session does not flush; first child append is pending.
        let c1 = append_ok(&mut store, &child, 3);
        assert_eq!(c1.depth, 2, "fork child continues cross-session depth");
        assert_eq!(c1.seq, 1);
        assert_eq!(c1.parent_id, Some(e2.id));
        let path = store.head_path(&child).unwrap();
        assert_eq!(
            path.iter().map(|e| e.depth).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(
            path.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![e1.id, e2.id, c1.id]
        );
        store.flush().unwrap();
        let path = store.head_path(&child).unwrap();
        assert_eq!(
            path.iter().map(|e| e.depth).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
    }

    #[test]
    fn set_head_branch_with_pending_tail_and_cross_session_reject() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = session(&mut store);
        let other = session(&mut store);
        let e1 = append_ok(&mut store, &sid, 1);
        let e2 = append_ok(&mut store, &sid, 2);
        let foreign = append_ok(&mut store, &other, 9);
        assert!(matches!(
            store.set_head(&sid, Some(foreign.id)),
            Err(StoreError::NotInSession)
        ));
        assert!(matches!(
            store.set_head(&sid, Some(999_999)),
            Err(StoreError::NotInSession)
        ));
        store.set_head(&sid, Some(e1.id)).unwrap();
        let branch = append_ok(&mut store, &sid, 3);
        assert_eq!(branch.parent_id, Some(e1.id));
        assert_eq!(branch.depth, 1);
        assert_eq!(branch.seq, 3, "rewound seq never reissued");
        let hp = store.head_path(&sid).unwrap();
        assert_eq!(
            hp.iter().map(|e| e.id).collect::<Vec<_>>(),
            vec![e1.id, branch.id]
        );
        assert_eq!(store.path(e2.id).unwrap().len(), 2, "old branch untouched");
        store.set_head(&sid, None).unwrap();
        assert_eq!(store.head_path(&sid).unwrap(), []);
        let root = append_ok(&mut store, &sid, 4);
        assert_eq!(root.parent_id, None);
        assert_eq!(root.depth, 0);
        assert_eq!(root.seq, 4);
    }
}
