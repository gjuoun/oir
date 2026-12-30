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
    fn jobs_agent_spawn_same_flush_counts_child_events() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let spawn = store
            .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
            .unwrap();
        let kid = make_child(&mut store, &owner, spawn.id, "worker", "w1");
        store
            .append(&kid, "user", "{}", AppendOptions::default())
            .unwrap();
        store
            .append(&kid, "assistant", "{}", AppendOptions::default())
            .unwrap();
        store.flush().unwrap();
        let jobs = store.jobs_for_root(&owner).unwrap();
        assert_eq!(jobs.len(), 1, "{jobs:?}");
        let job = &jobs[0];
        assert_eq!(job.spawn_event_id, spawn.id);
        assert_eq!(job.session_id.as_deref(), Some(kid.as_str()));
        assert_eq!(job.parent_session, owner);
        assert_eq!(job.root_session, owner);
        assert_eq!(job.kind, "agent_spawn");
        assert_eq!(job.agent, "worker");
        assert_eq!(job.name, "w1");
        assert_eq!(job.status, "running");
        assert_eq!(job.created_ns, spawn.ts_ns);
        assert_eq!(job.updated_ns, spawn.ts_ns);
        assert_eq!(job.ended_ns, None);
        assert_eq!(job.n_events, 2);
    }

    #[test]
    fn jobs_spawn_report_same_and_cross_flush() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let s1 = store
            .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
            .unwrap();
        let _k1 = make_child(&mut store, &owner, s1.id, "worker", "");
        let r1 = report(&mut store, &owner, s1.id, "done");
        let s2 = store
            .append(&owner, "agent_spawn", "{}", spawn_opts("queued"))
            .unwrap();
        let _k2 = make_child(&mut store, &owner, s2.id, "worker", "");
        store.flush().unwrap();
        let jobs = store.jobs_for_root(&owner).unwrap();
        assert_eq!(jobs.len(), 2, "{jobs:?}");
        assert_eq!(jobs[0].status, "done");
        assert_eq!(jobs[0].ended_ns, Some(r1.ts_ns));
        assert_eq!(jobs[0].updated_ns, r1.ts_ns);
        assert_eq!(jobs[1].status, "queued");
        assert_eq!(jobs[1].ended_ns, None, "queued is not terminal");
        let r2 = report(&mut store, &owner, s2.id, "timeout");
        store.flush().unwrap();
        let jobs = store.jobs_for_root(&owner).unwrap();
        assert_eq!(jobs[1].status, "timeout");
        assert_eq!(jobs[1].ended_ns, Some(r2.ts_ns));
    }

    #[test]
    fn jobs_peer_spawn_in_child_resolves_owner_parent() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let kid = store
            .create_session(
                "/tmp/jobs",
                SessionOptions {
                    parent_session: owner.clone(),
                    agent: "peer:agy".to_owned(),
                    name: "p1".to_owned(),
                    ..SessionOptions::default()
                },
            )
            .unwrap();
        let spawn = store
            .append(&kid, "peer_spawn", "{}", spawn_opts("running"))
            .unwrap();
        store.set_spawn_event(&kid, Some(spawn.id)).unwrap();
        store.flush().unwrap();
        let jobs = store.jobs_for_root(&owner).unwrap();
        assert_eq!(jobs.len(), 1, "{jobs:?}");
        assert_eq!(jobs[0].session_id.as_deref(), Some(kid.as_str()));
        assert_eq!(jobs[0].parent_session, owner);
        assert_eq!(jobs[0].root_session, owner);
        assert_eq!(jobs[0].kind, "peer_spawn");
        assert_eq!(jobs[0].agent, "peer:agy");
        assert_eq!(jobs[0].name, "p1");
        assert_eq!(jobs[0].status, "running");
    }

    #[test]
    fn jobs_bash_job_sessionless_row() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let ev = store
            .append(
                &owner,
                "bash_job",
                "{}",
                AppendOptions {
                    job_status: Some("done".into()),
                    job_name: "echo hi".into(),
                    ..Default::default()
                },
            )
            .unwrap();
        store.flush().unwrap();
        let jobs = store.jobs_for_root(&owner).unwrap();
        assert_eq!(jobs.len(), 1, "{jobs:?}");
        let job = &jobs[0];
        assert_eq!(job.spawn_event_id, ev.id);
        assert_eq!(job.session_id, None);
        assert_eq!(job.parent_session, owner);
        assert_eq!(job.root_session, owner);
        assert_eq!(job.kind, "bash_job");
        assert_eq!(job.agent, "bash");
        assert_eq!(job.name, "echo hi");
        assert_eq!(job.status, "done");
        assert_eq!(job.ended_ns, Some(ev.ts_ns));
        assert_eq!(job.n_events, 1);
    }

    #[test]
    fn jobs_child_appends_bump_n_events() {
        let mut store = Store::open(":memory:").unwrap();
        let owner = make_root(&mut store);
        let spawn = store
            .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
            .unwrap();
        let kid = make_child(&mut store, &owner, spawn.id, "worker", "");
        store.flush().unwrap();
        let before = store.jobs_for_root(&owner).unwrap()[0].clone();
        assert_eq!(before.n_events, 0);
        let e = store
            .append(&kid, "user", "{}", AppendOptions::default())
            .unwrap();
        store
            .append(&kid, "assistant", "{}", AppendOptions::default())
            .unwrap();
        store.flush().unwrap();
        let after: JobInfo = store.jobs_for_root(&owner).unwrap()[0].clone();
        assert_eq!(after.n_events, 2);
        assert!(after.updated_ns >= e.ts_ns);
        store
            .append(&owner, "user", "{}", AppendOptions::default())
            .unwrap();
        store.flush().unwrap();
        let again = store.jobs_for_root(&owner).unwrap()[0].clone();
        assert_eq!(again.n_events, 2, "parent events do not bump the child job");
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
        store.flush().unwrap();
        let fresh = store.jobs_for_root(&owner).unwrap();
        assert_eq!(fresh.len(), 2, "{fresh:?}");
        store.lock_conn().execute("DELETE FROM jobs", []).unwrap();
        assert_eq!(store.jobs_for_root(&owner).unwrap(), Vec::<JobInfo>::new());
        store.rebuild_jobs().unwrap();
        let rebuilt = store.jobs_for_root(&owner).unwrap();
        assert_eq!(rebuilt, fresh);
    }
}
