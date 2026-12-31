mod suite {
    use crate::kernel::store::{JobInfo, Store};

    use super::super::migrate_fixture::build_v7_fixture;
    use super::super::{remove_db, temp_db};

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
        assert_eq!(
            store.jobs_for_root("s_root01").unwrap(),
            Vec::<JobInfo>::new()
        );
        store.rebuild_jobs().unwrap();
        assert_eq!(store.jobs_for_root("s_root01").unwrap(), jobs);
        drop(store);
        remove_db(&path);
    }

    #[test]
    fn store_migrates_v7_report_and_bash_statuses() {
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
}
