mod suite {
    use crate::kernel::store::{AppendOptions, JobInfo, SessionOptions, Store};

    fn make_root(store: &mut Store) -> String {
        store
            .create_session("/tmp/jobs", SessionOptions::default())
            .unwrap()
    }

    fn make_child(store: &mut Store, parent: &str, spawn: i64, agent: &str, name: &str) -> String {
        store
            .create_session(
                "/tmp/jobs",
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

    fn spawn_opts(status: &str) -> AppendOptions {
        AppendOptions {
            job_status: Some(status.to_owned()),
            ..AppendOptions::default()
        }
    }

    fn report(
        store: &mut Store,
        sid: &str,
        spawn: i64,
        status: &str,
    ) -> crate::kernel::store::Event {
        store
            .append(
                sid,
                "context",
                "{}",
                AppendOptions {
                    job_status: Some(status.to_owned()),
                    job_ref: Some(spawn),
                    ..Default::default()
                },
            )
            .unwrap()
    }

    #[test]
    fn jobs_rebuild_after_delete_reproduces_rows() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let s1 = store
            .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
            .unwrap();
        let k1 = make_child(&mut store, &owner, s1.id, "worker", "w1");
        store
            .append(&k1, "user", "{}", AppendOptions::default())
            .unwrap();
        report(&mut store, &owner, s1.id, "error");
        let s2 = store
            .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
            .unwrap();
        let _k2 = make_child(&mut store, &owner, s2.id, "reviewer", "");
        store
            .append(
                &owner,
                "bash_job",
                "{\"job_id\":\"j1\",\"command\":\"echo hi\\nsecond\",\"exit_code\":0,\"outcome\":\"done\"}",
                AppendOptions {
                    job_status: Some("done".into()),
                    job_name: "echo hi".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        store.flush().unwrap();
        let fresh = store.jobs_for_root(&owner).unwrap();
        assert_eq!(fresh.len(), 3, "{fresh:?}");
        assert_eq!(fresh[2].name, "echo hi");
        store.lock_conn().execute("DELETE FROM jobs", []).unwrap();
        assert_eq!(store.jobs_for_root(&owner).unwrap(), Vec::<JobInfo>::new());
        store.rebuild_jobs().unwrap();
        let rebuilt = store.jobs_for_root(&owner).unwrap();
        assert_eq!(rebuilt, fresh);
    }

    #[test]
    fn jobs_rebuild_bash_job_name_from_payload_command() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let good = store
            .append(
                &owner,
                "bash_job",
                "{\"job_id\":\"j1\",\"command\":\"echo hi\\nsecond\",\"exit_code\":0,\"outcome\":\"done\"}",
                AppendOptions {
                    job_status: Some("done".into()),
                    job_name: "echo hi".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        store
            .append(
                &owner,
                "bash_job",
                "not-json",
                AppendOptions {
                    job_status: Some("running".into()),
                    ..Default::default()
                },
            )
            .unwrap();
        store.flush().unwrap();
        let fresh = store.jobs_for_root(&owner).unwrap();
        assert_eq!(fresh.len(), 2, "{fresh:?}");
        assert_eq!(fresh[0].spawn_event_id, good.id);
        assert_eq!(fresh[0].agent, "bash");
        assert_eq!(fresh[0].name, "echo hi");
        assert_eq!(fresh[1].name, "", "invalid JSON falls back to empty name");
        store.lock_conn().execute("DELETE FROM jobs", []).unwrap();
        store.rebuild_jobs().unwrap();
        let rebuilt = store.jobs_for_root(&owner).unwrap();
        assert_eq!(rebuilt, fresh);
    }

    #[test]
    fn jobs_rebuild_null_status_keeps_terminal_ended_ns() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let spawn = store
            .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
            .unwrap();
        let _kid = make_child(&mut store, &owner, spawn.id, "worker", "w");
        let done = report(&mut store, &owner, spawn.id, "done");
        let after = store
            .append(
                &owner,
                "context",
                "{}",
                AppendOptions {
                    job_ref: Some(spawn.id),
                    ..Default::default()
                },
            )
            .unwrap();
        store.flush().unwrap();
        let fresh = store.jobs_for_root(&owner).unwrap();
        assert_eq!(fresh.len(), 1, "{fresh:?}");
        assert_eq!(fresh[0].status, "done");
        assert_eq!(fresh[0].ended_ns, Some(done.ts_ns));
        assert_eq!(fresh[0].updated_ns, after.ts_ns);
        store.lock_conn().execute("DELETE FROM jobs", []).unwrap();
        store.rebuild_jobs().unwrap();
        let rebuilt = store.jobs_for_root(&owner).unwrap();
        assert_eq!(rebuilt, fresh);
    }
}
