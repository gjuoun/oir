use super::migrate_fixture::build_v7_fixture;
use super::{remove_db, suite_child as child, suite_root as root, suite_status as status, temp_db};
use crate::kernel::store::{AppendOptions, JobInfo, SessionOptions, Store};
#[test]
fn history_session_summary_fields() {
    let mut store = Store::open(":memory:").unwrap();
    let opts = SessionOptions {
        title: "My title".to_owned(),
        model: "m1".to_owned(),
        effort: "high".to_owned(),
        ..SessionOptions::default()
    };
    let sid = store.create_session("/tmp/hist", opts).unwrap();
    let append_opts = AppendOptions {
        tokens_in: 11,
        tokens_out: 7,
        cost_micro: 5,
        ..Default::default()
    };
    let e1 = store.append(&sid, "user", "{}", append_opts).unwrap();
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
    let kid = child(&mut store, &sid, e1.id, "worker", "w1").expect("child session");
    let ks = store.session_summary(&kid).unwrap().expect("child summary");
    assert_eq!(ks.parent_session, sid);
    assert_eq!(ks.root_session, sid);
    assert_eq!(ks.spawn_event, Some(e1.id));
    assert_eq!(ks.agent, "worker");
    assert_eq!(ks.name, "w1");
    assert_eq!(ks.n_events, 0);
    let mut store = Store::open(":memory:").unwrap();
    let sid = root(&mut store).expect("root session");
    let __c1 = store.append(&sid, "agent_spawn", "{}", status("running"));
    let spawn1 = __c1.unwrap();
    let kid = child(&mut store, &sid, spawn1.id, "worker", "w1").expect("child session");
    let __c2 = store.append(&kid, "user", "{}", AppendOptions::default());
    __c2.unwrap();
    let __c3 = store.append(&kid, "peer_spawn", "{}", status("running"));
    let spawn2 = __c3.unwrap();
    let gkid = child(&mut store, &kid, spawn2.id, "peer:agy", "agy1").expect("child session");
    let __c1 = store.append(&gkid, "user", "{}", AppendOptions::default());
    __c1.unwrap();
    let bash_opts = AppendOptions {
        job_name: "printf hi".to_owned(),
        ..status("done")
    };
    let bash = store.append(&sid, "bash_job", "{}", bash_opts).unwrap();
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
    let agent_session = agent.session.as_ref().expect("agent session");
    assert_eq!(agent_session.parent_session, sid);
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
    let mut store = Store::open(":memory:").unwrap();
    let sid = root(&mut store).expect("root session");
    let mut seqs = Vec::new();
    for _ in 0..5 {
        let ev = store
            .append(&sid, "context", "{}", AppendOptions::default())
            .unwrap();
        seqs.push(ev.seq);
    }
    let seq_list = |events: &[crate::kernel::store::Event]| -> Vec<i64> {
        events.iter().map(|e| e.seq).collect::<Vec<_>>()
    };
    let prefix = &sid[..sid.len() - 1];
    let p1 = store.history_events(prefix, 0, 2).unwrap();
    assert_eq!(seq_list(&p1.events), seqs[..2]);
    assert_eq!(p1.next_cursor.session_id, sid);
    assert_eq!(p1.next_cursor.seq, seqs[1]);
    assert!(p1.has_more);
    let p2 = store.history_events(&sid, p1.next_cursor.seq, 2).unwrap();
    assert_eq!(seq_list(&p2.events), seqs[2..4]);
    assert_eq!(p2.next_cursor.seq, seqs[3]);
    assert!(p2.has_more);
    let p3 = store.history_events(&sid, p2.next_cursor.seq, 2).unwrap();
    assert_eq!(seq_list(&p3.events), seqs[4..]);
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
fn store_migrates_v7_jobs_projection() {
    let path = temp_db("migrate_jobs");
    build_v7_fixture(&path);
    let store = Store::open(&path).unwrap();
    let jobs = store.jobs_for_root("s_root01").unwrap();
    assert_eq!(jobs.len(), 3, "{jobs:?}");
    let agent = &jobs[0];
    assert_eq!(agent.kind, "agent_spawn");
    assert_eq!(agent.session_id.as_deref(), Some("s_child1"));
    assert_eq!(agent.parent_session, "s_root01");
    assert_eq!(agent.root_session, "s_root01");
    assert_eq!(agent.agent, "finder");
    assert_eq!(agent.name, "lookup");
    assert_eq!(agent.status, "done");
    assert_eq!(agent.created_ns, 1_400);
    assert_eq!(agent.updated_ns, 1_700);
    assert_eq!(agent.ended_ns, Some(1_700));
    assert_eq!(agent.n_events, 2);
    let peer = &jobs[1];
    assert_eq!(peer.kind, "peer_spawn");
    assert_eq!(peer.session_id.as_deref(), Some("s_peer01"));
    assert_eq!(peer.parent_session, "s_root01");
    assert_eq!(peer.root_session, "s_root01");
    assert_eq!(peer.agent, "peer:helper");
    assert_eq!(peer.name, "peerjob");
    assert_eq!(peer.status, "done");
    assert_eq!(peer.created_ns, 1_910);
    assert_eq!(peer.updated_ns, 2_200);
    assert_eq!(peer.ended_ns, Some(2_200));
    assert_eq!(peer.n_events, 3);
    let bash = &jobs[2];
    assert_eq!(bash.kind, "bash_job");
    assert_eq!(bash.session_id, None);
    assert_eq!(bash.parent_session, "s_root01");
    assert_eq!(bash.root_session, "s_root01");
    assert_eq!(bash.agent, "bash");
    assert_eq!(bash.name, "echo hi");
    assert_eq!(bash.status, "done");
    assert_eq!(bash.ended_ns, Some(2_300));
    assert_eq!(bash.n_events, 1);
    // Event job columns: reports link to their spawn; the orphan
    // report, bash_job and peer_turn carry no job_ref/job_status.
    let evs = store.events_after_seq("s_root01", 0, 100).unwrap();
    let by_seq = |seq: i64| evs.iter().find(|e| e.seq == seq).unwrap();
    assert_eq!(by_seq(6).job_status.as_deref(), Some("running"));
    assert_eq!(by_seq(7).job_ref, Some(6));
    assert_eq!(by_seq(7).job_status.as_deref(), Some("done"));
    assert_eq!(by_seq(9).job_ref, Some(11));
    assert_eq!(by_seq(9).job_status.as_deref(), Some("done"));
    assert_eq!(by_seq(10).job_ref, None);
    assert_eq!(by_seq(10).job_status.as_deref(), Some("done"));
    assert_eq!(by_seq(11).job_ref, None);
    assert_eq!(by_seq(11).job_status, None);
    let peer_evs = store.events_after_seq("s_peer01", 0, 100).unwrap();
    assert_eq!(peer_evs[0].job_status.as_deref(), Some("running"));
    let turn = peer_evs.iter().find(|e| e.kind == "peer_turn").unwrap();
    assert_eq!(turn.job_ref, None);
    assert_eq!(turn.job_status, None);
    // rebuild_jobs reproduces the migrated rows exactly.
    store.lock_conn().execute("DELETE FROM jobs", []).unwrap();
    let __a = store.jobs_for_root("s_root01").unwrap();
    assert_eq!(__a, Vec::<JobInfo>::new());
    store.rebuild_jobs().unwrap();
    assert_eq!(store.jobs_for_root("s_root01").unwrap(), jobs);
    drop(store);
    remove_db(&path);
    for (raw, expected) in [
        ("completed", "done"),
        ("end_turn", "done"),
        ("", "done"),
        ("cancelled", "cancelled"),
        ("timeout", "timeout"),
        ("killed", "killed"),
        ("weird", "error"),
    ] {
        let path = temp_db("migrate_status");
        build_v7_fixture(&path);
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            let payload = format!(r#"{{"job_id":"s_peer01","status":"{raw}"}}"#);
            conn.execute(
                "UPDATE events SET payload = ?1 WHERE id = 'e_r1_09'",
                rusqlite::params![payload.as_bytes()],
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let jobs = store.jobs_for_root("s_root01").unwrap();
        assert_eq!(jobs[1].status, expected, "report status {raw:?}");
        drop(store);
        remove_db(&path);
    }
    // bash_job without outcome/status falls back to exit_code, and
    // an absent exit_code stays running.
    for (payload, expected) in [
        (r#"{"job_id":"j","command":"c","exit_code":2}"#, "error"),
        (r#"{"job_id":"j","command":"c"}"#, "running"),
    ] {
        let path = temp_db("migrate_bash");
        build_v7_fixture(&path);
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute(
                "UPDATE events SET payload = ?1 WHERE id = 'e_r1_10'",
                rusqlite::params![payload.as_bytes()],
            )
            .unwrap();
        }
        let store = Store::open(&path).unwrap();
        let jobs = store.jobs_for_root("s_root01").unwrap();
        assert_eq!(jobs[2].status, expected, "bash payload {payload}");
        drop(store);
        remove_db(&path);
    }
}
