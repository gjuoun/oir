mod suite {
    use rusqlite::params;

    use crate::kernel::store::{AppendOptions, Event, SessionOptions, Store, StoreError};

    #[test]
    fn store_append_and_head() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = store
            .create_session("/tmp/a", SessionOptions::default())
            .unwrap();

        let e1 = store
            .append(&sid, "user", "{\"text\":\"hi\"}", AppendOptions::default())
            .unwrap();
        assert!(e1.id >= 1);
        assert_eq!(e1.parent_id, None);
        assert_eq!(e1.seq, 1);
        assert_eq!(e1.depth, 0);
        assert_eq!(e1.session_id, sid);
        assert_eq!(e1.kind, "user");
        assert_eq!(e1.payload, "{\"text\":\"hi\"}");
        let s = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(s.head, Some(e1.id));
        assert_eq!(s.n_events, 1);

        let e2 = store
            .append(
                &sid,
                "assistant",
                "{\"text\":\"hello\"}",
                AppendOptions::default(),
            )
            .unwrap();
        assert_eq!(e2.parent_id, Some(e1.id));
        assert_eq!(e2.seq, 2);
        assert_eq!(e2.depth, 1);
        let s = store.get_session(&sid).unwrap().unwrap();
        assert_eq!(s.head, Some(e2.id));
        assert_eq!(s.n_events, 2);

        // Unknown session.
        assert!(matches!(
            store.append("no_such", "user", "{}", AppendOptions::default()),
            Err(StoreError::NotFound)
        ));

        // Non-default options round-trip through the row.
        let e3 = store
            .append(
                &sid,
                "tool_result",
                "{\"ok\":true}",
                AppendOptions {
                    tokens_in: 11,
                    tokens_out: 7,
                    tainted: true,
                    job_status: Some("done".into()),
                    job_ref: Some(e1.id),
                    job_name: "job-x".into(),
                    cost_micro: 5,
                },
            )
            .unwrap();
        assert_eq!(e3.parent_id, Some(e2.id));
        assert_eq!(e3.tokens_in, 11);
        assert_eq!(e3.tokens_out, 7);
        assert!(e3.tainted);
        assert_eq!(e3.job_status.as_deref(), Some("done"));
        assert_eq!(e3.job_ref, Some(e1.id));
        assert_eq!(e3.cost_micro, 5);
        store.flush().unwrap();
        let (job_status, job_ref, tokens_in, tokens_out, cost, tainted): (
            Option<String>,
            Option<i64>,
            i64,
            i64,
            i64,
            i64,
        ) = store
            .lock_conn()
            .query_row(
                "SELECT job_status, job_ref, tokens_in, tokens_out, cost_micro, tainted FROM events WHERE id = ?1",
                params![e3.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?)),
            )
            .unwrap();
        assert_eq!(job_status.as_deref(), Some("done"));
        assert_eq!(job_ref, Some(e1.id));
        assert_eq!(tokens_in, 11);
        assert_eq!(tokens_out, 7);
        assert_eq!(cost, 5);
        assert_eq!(tainted, 1);
        assert_eq!(store.list_sessions(10).unwrap()[0].n_events, 3);
    }

    #[test]
    fn store_persists_tool_result_images_payload() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = store
            .create_session("/tmp/a", SessionOptions::default())
            .unwrap();
        let payload = concat!(
            r#"{"tool_use_id":"t1","name":"read","#,
            r#""content":"[image/png image pic.png, 24 bytes, 2x1]","is_error":false,"#,
            r#""images":[{"media_type":"image/png","data":"iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}]}"#
        );
        store
            .append(&sid, "tool_result", payload, AppendOptions::default())
            .unwrap();
        let path = store.head_path(&sid).unwrap();
        assert_eq!(path.len(), 1);
        let v: serde_json::Value = serde_json::from_str(&path[0].payload).unwrap();
        let images = v["images"].as_array().expect("images array");
        assert_eq!(images.len(), 1);
        assert_eq!(images[0]["media_type"], "image/png");
        assert_eq!(images[0]["data"], "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB");
    }

    fn kinds(events: &[Event]) -> Vec<&str> {
        events.iter().map(|e| e.kind.as_str()).collect()
    }

    fn ids(events: &[Event]) -> Vec<i64> {
        events.iter().map(|e| e.id).collect()
    }

    #[test]
    fn store_event_path() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = store
            .create_session("/tmp/a", SessionOptions::default())
            .unwrap();
        let e1 = store
            .append(&sid, "user", "{}", AppendOptions::default())
            .unwrap();
        let e2 = store
            .append(&sid, "assistant", "{}", AppendOptions::default())
            .unwrap();
        let e3 = store
            .append(&sid, "tool_result", "{}", AppendOptions::default())
            .unwrap();

        let path = store.path(e3.id).unwrap();
        assert_eq!(kinds(&path), ["user", "assistant", "tool_result"]);
        assert_eq!(ids(&path), [e1.id, e2.id, e3.id]);
        assert_eq!(
            path.iter().map(|e| e.depth).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(store.head_path(&sid).unwrap(), path);

        // Rewind the head to e2: the next append forks a new branch.
        store.set_head(&sid, Some(e2.id)).unwrap();
        assert_eq!(
            kinds(&store.head_path(&sid).unwrap()),
            ["user", "assistant"]
        );
        let e4 = store
            .append(&sid, "user", "{}", AppendOptions::default())
            .unwrap();
        assert_eq!(e4.parent_id, Some(e2.id));
        assert_eq!(
            kinds(&store.path(e4.id).unwrap()),
            ["user", "assistant", "user"]
        );
        // The old branch is untouched.
        assert_eq!(
            kinds(&store.path(e3.id).unwrap()),
            ["user", "assistant", "tool_result"]
        );

        // The head can switch back onto the old branch.
        store.set_head(&sid, Some(e3.id)).unwrap();
        assert_eq!(ids(&store.head_path(&sid).unwrap()), [e1.id, e2.id, e3.id]);

        // Clearing the head starts a new root on the next append.
        store.set_head(&sid, None).unwrap();
        assert_eq!(store.head_path(&sid).unwrap(), []);
        let e5 = store
            .append(&sid, "user", "{}", AppendOptions::default())
            .unwrap();
        assert_eq!(e5.parent_id, None);
        assert_eq!(store.path(e5.id).unwrap().len(), 1);

        // Events from another session are rejected.
        let other_sid = store
            .create_session("/tmp/b", SessionOptions::default())
            .unwrap();
        let other = store
            .append(&other_sid, "user", "{}", AppendOptions::default())
            .unwrap();
        assert!(matches!(
            store.set_head(&sid, Some(other.id)),
            Err(StoreError::NotInSession)
        ));

        // Unknown session is an error, never a silent no-op.
        assert!(matches!(
            store.set_head("no_such_session", None),
            Err(StoreError::NotFound)
        ));

        assert_eq!(store.path(0).unwrap(), []);
        assert_eq!(store.head_path("no_such").unwrap(), []);
    }
}
