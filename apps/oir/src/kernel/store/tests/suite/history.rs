mod suite {
    use crate::kernel::store::{AppendOptions, SessionOptions, Store};

    fn root(store: &mut Store) -> String {
        store
            .create_session("/tmp/hub", SessionOptions::default())
            .unwrap()
    }
    fn child(store: &mut Store, parent: &str, spawn: i64, agent: &str, name: &str) -> String {
        store
            .create_session(
                "/tmp/hub",
                SessionOptions {
                    parent_session: parent.to_owned(),
                    spawn_event: Some(spawn),
                    agent: agent.to_owned(),
                    name: name.to_owned(),
                    ..SessionOptions::default()
                },
            )
            .unwrap()
    }
    fn status(status: &str) -> AppendOptions {
        AppendOptions {
            job_status: Some(status.to_owned()),
            ..AppendOptions::default()
        }
    }

    #[test]
    fn history_session_summary_fields() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = store
            .create_session(
                "/tmp/hist",
                SessionOptions {
                    title: "My title".to_owned(),
                    model: "m1".to_owned(),
                    effort: "high".to_owned(),
                    ..SessionOptions::default()
                },
            )
            .unwrap();
        let e1 = store
            .append(
                &sid,
                "user",
                "{}",
                AppendOptions {
                    tokens_in: 11,
                    tokens_out: 7,
                    cost_micro: 5,
                    ..Default::default()
                },
            )
            .unwrap();
        let s = store.session_summary(&sid).unwrap().expect("summary");
        assert_eq!(s.id, sid);
        assert!(s.created_ns > 0);
        assert!(s.updated_ns >= e1.ts_ns);
        assert_eq!(s.head, Some(e1.id));
        assert_eq!(s.head_seq, e1.seq);
        assert_eq!(s.cwd, "/tmp/hist");
        assert_eq!(s.title, "My title");
        assert_eq!(s.n_events, 1);
        assert_eq!(s.parent_session, "");
        assert_eq!(s.root_session, sid);
        assert_eq!(s.spawn_event, None);
        assert_eq!(s.agent, "");
        assert_eq!(s.name, "");
        assert_eq!(s.model, "m1");
        assert_eq!(s.effort, "high");
        assert_eq!(s.tokens_in_total, 11);
        assert_eq!(s.tokens_out_total, 7);
        assert_eq!(s.cost_micro_total, 5);
        assert!(store.session_summary("no_such").unwrap().is_none());
        let kid = child(&mut store, &sid, e1.id, "worker", "w1");
        let ks = store.session_summary(&kid).unwrap().expect("child summary");
        assert_eq!(ks.parent_session, sid);
        assert_eq!(ks.root_session, sid);
        assert_eq!(ks.spawn_event, Some(e1.id));
        assert_eq!(ks.agent, "worker");
        assert_eq!(ks.name, "w1");
        assert_eq!(ks.n_events, 0);
    }

    #[test]
    fn history_events_cursor_pagination() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = root(&mut store);
        let mut seqs = Vec::new();
        for _ in 0..5 {
            seqs.push(
                store
                    .append(&sid, "context", "{}", AppendOptions::default())
                    .unwrap()
                    .seq,
            );
        }
        let prefix = &sid[..sid.len() - 1];
        let p1 = store.history_events(prefix, 0, 2).unwrap();
        assert_eq!(
            p1.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            seqs[..2]
        );
        assert_eq!(p1.next_cursor.session_id, sid);
        assert_eq!(p1.next_cursor.seq, seqs[1]);
        assert!(p1.has_more);
        let p2 = store.history_events(&sid, p1.next_cursor.seq, 2).unwrap();
        assert_eq!(
            p2.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            seqs[2..4]
        );
        assert_eq!(p2.next_cursor.seq, seqs[3]);
        assert!(p2.has_more);
        let p3 = store.history_events(&sid, p2.next_cursor.seq, 2).unwrap();
        assert_eq!(
            p3.events.iter().map(|e| e.seq).collect::<Vec<_>>(),
            seqs[4..]
        );
        assert_eq!(p3.next_cursor.seq, seqs[4]);
        assert!(!p3.has_more);
        let p4 = store.history_events(&sid, p3.next_cursor.seq, 2).unwrap();
        assert_eq!(p4.events.len(), 0);
        assert_eq!(p4.next_cursor.seq, seqs[4], "empty page keeps cursor");
        assert!(!p4.has_more);
        let p0 = store.history_events(&sid, 0, 0).unwrap();
        assert_eq!(p0.events.len(), 0);
        assert_eq!(p0.next_cursor.seq, 0);
        assert!(p0.has_more, "limit 0 still reports pending events");
    }

    #[test]
    fn history_job_tree_nests_jobs_and_sessions() {
        let mut store = Store::open(":memory:").unwrap();
        let sid = root(&mut store);
        let spawn1 = store
            .append(&sid, "agent_spawn", "{}", status("running"))
            .unwrap();
        let kid = child(&mut store, &sid, spawn1.id, "worker", "w1");
        store
            .append(&kid, "user", "{}", AppendOptions::default())
            .unwrap();
        let spawn2 = store
            .append(&kid, "peer_spawn", "{}", status("running"))
            .unwrap();
        let gkid = child(&mut store, &kid, spawn2.id, "peer:agy", "agy1");
        store
            .append(&gkid, "user", "{}", AppendOptions::default())
            .unwrap();
        let bash = store
            .append(
                &sid,
                "bash_job",
                "{}",
                AppendOptions {
                    job_status: Some("done".to_owned()),
                    job_name: "printf hi".to_owned(),
                    ..Default::default()
                },
            )
            .unwrap();
        assert!(bash.id > spawn2.id);
        let tree = store.job_tree(&sid).unwrap();
        assert_eq!(tree.root_session, sid);
        assert_eq!(tree.root.as_ref().expect("root summary").id, sid);
        let job_kinds: Vec<&str> = tree.jobs.iter().map(|j| j.kind.as_str()).collect();
        assert_eq!(job_kinds, ["agent_spawn", "peer_spawn", "bash_job"]);
        let session_ids: Vec<&str> = tree.sessions.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(session_ids, [sid.as_str(), kid.as_str(), gkid.as_str()]);
        assert_eq!(tree.tree.len(), 2, "top level: agent + bash");
        let agent = tree
            .tree
            .iter()
            .find(|n| n.job.kind == "agent_spawn")
            .expect("agent node");
        assert_eq!(agent.job.session_id.as_deref(), Some(kid.as_str()));
        assert_eq!(
            agent
                .session
                .as_ref()
                .expect("agent session")
                .parent_session,
            sid
        );
        assert_eq!(agent.children.len(), 1);
        let peer = &agent.children[0];
        assert_eq!(peer.job.kind, "peer_spawn");
        assert_eq!(peer.job.parent_session, kid);
        assert_eq!(peer.session.as_ref().expect("peer session").id, gkid);
        assert_eq!(peer.children.len(), 0);
        let bash_node = tree
            .tree
            .iter()
            .find(|n| n.job.kind == "bash_job")
            .expect("bash node");
        assert_eq!(bash_node.job.session_id, None);
        assert!(bash_node.session.is_none());
        assert_eq!(bash_node.children.len(), 0);
    }
}
