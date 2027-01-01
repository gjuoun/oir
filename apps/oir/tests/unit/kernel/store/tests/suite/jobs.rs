use super::{
    suite_child as make_child, suite_report as report, suite_root as make_root,
    suite_status as spawn_opts,
};
use crate::kernel::store::{AppendOptions, Event, JobInfo, SessionOptions, Store};
fn append(store: &mut Store, sid: &str, kind: &str, opts: AppendOptions) -> Event {
    store.append(sid, kind, "{}", opts).unwrap()
}
#[test]
fn jobs_agent_spawn_same_flush_counts_child_events() {
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let spawn = append(&mut store, &owner, "agent_spawn", spawn_opts("running"));
    let kid = make_child(&mut store, &owner, spawn.id, "worker", "w1").expect("child session");
    append(&mut store, &kid, "user", AppendOptions::default());
    append(&mut store, &kid, "assistant", AppendOptions::default());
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
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let spawn = append(&mut store, &owner, "agent_spawn", spawn_opts("running"));
    let kid = make_child(&mut store, &owner, spawn.id, "worker", "").expect("child session");
    store.flush().unwrap();
    let before = store.jobs_for_root(&owner).unwrap()[0].clone();
    assert_eq!(before.n_events, 0);
    let e = append(&mut store, &kid, "user", AppendOptions::default());
    append(&mut store, &kid, "assistant", AppendOptions::default());
    store.flush().unwrap();
    let after: JobInfo = store.jobs_for_root(&owner).unwrap()[0].clone();
    assert_eq!(after.n_events, 2);
    assert!(after.updated_ns >= e.ts_ns);
    append(&mut store, &owner, "user", AppendOptions::default());
    store.flush().unwrap();
    let again = store.jobs_for_root(&owner).unwrap()[0].clone();
    assert_eq!(again.n_events, 2, "parent events do not bump the child job");
}
#[test]
fn jobs_spawn_report_same_and_cross_flush() {
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let s1 = append(&mut store, &owner, "agent_spawn", spawn_opts("running"));
    let _k1 = make_child(&mut store, &owner, s1.id, "worker", "").expect("child session");
    let r1 = report(&mut store, &owner, s1.id, "done");
    let s2 = append(&mut store, &owner, "agent_spawn", spawn_opts("queued"));
    let _k2 = make_child(&mut store, &owner, s2.id, "worker", "").expect("child session");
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
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let opts = AppendOptions {
        job_name: "echo hi".into(),
        ..spawn_opts("done")
    };
    let ev = append(&mut store, &owner, "bash_job", opts);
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
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let opts = SessionOptions {
        parent_session: owner.clone(),
        agent: "peer:agy".to_owned(),
        name: "p1".to_owned(),
        ..SessionOptions::default()
    };
    let kid = store.create_session("/tmp/jobs", opts).unwrap();
    let spawn = append(&mut store, &kid, "peer_spawn", spawn_opts("running"));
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
const BASH_PAYLOAD: &str =
    "{\"job_id\":\"j1\",\"command\":\"echo hi\\nsecond\",\"exit_code\":0,\"outcome\":\"done\"}";
fn rebuild_roundtrip(store: &mut Store, owner: &str) -> Vec<JobInfo> {
    let fresh = store.jobs_for_root(owner).unwrap();
    store.lock_conn().execute("DELETE FROM jobs", []).unwrap();
    assert_eq!(store.jobs_for_root(owner).unwrap(), Vec::<JobInfo>::new());
    store.rebuild_jobs().unwrap();
    let rebuilt = store.jobs_for_root(owner).unwrap();
    assert_eq!(rebuilt, fresh);
    fresh
}
#[test]
fn jobs_rebuild_after_delete_reproduces_rows() {
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let s1 = store
        .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
        .unwrap();
    let k1 = make_child(&mut store, &owner, s1.id, "worker", "w1").expect("child session");
    let __c1 = store.append(&k1, "user", "{}", AppendOptions::default());
    __c1.unwrap();
    report(&mut store, &owner, s1.id, "error");
    let s2 = store
        .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
        .unwrap();
    let _k2 = make_child(&mut store, &owner, s2.id, "reviewer", "").expect("child session");
    let bash_opts = AppendOptions {
        job_name: "echo hi".into(),
        ..spawn_opts("done")
    };
    let __c2 = store.append(&owner, "bash_job", BASH_PAYLOAD, bash_opts);
    __c2.unwrap();
    store.flush().unwrap();
    let fresh = store.jobs_for_root(&owner).unwrap();
    assert_eq!(fresh.len(), 3, "{fresh:?}");
    assert_eq!(fresh[2].name, "echo hi");
    store.lock_conn().execute("DELETE FROM jobs", []).unwrap();
    assert_eq!(store.jobs_for_root(&owner).unwrap(), Vec::<JobInfo>::new());
    store.rebuild_jobs().unwrap();
    let rebuilt = store.jobs_for_root(&owner).unwrap();
    assert_eq!(rebuilt, fresh);
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let bash_opts = AppendOptions {
        job_name: "echo hi".into(),
        ..spawn_opts("done")
    };
    let __c3 = store.append(&owner, "bash_job", BASH_PAYLOAD, bash_opts);
    let good = __c3.unwrap();
    store
        .append(&owner, "bash_job", "not-json", spawn_opts("running"))
        .unwrap();
    store.flush().unwrap();
    let fresh = store.jobs_for_root(&owner).unwrap();
    assert_eq!(fresh.len(), 2, "{fresh:?}");
    assert_eq!(fresh[0].spawn_event_id, good.id);
    assert_eq!(fresh[0].agent, "bash");
    assert_eq!(fresh[0].name, "echo hi");
    assert_eq!(fresh[1].name, "", "invalid JSON falls back to empty name");
    let fresh = rebuild_roundtrip(&mut store, &owner);
    assert_eq!(fresh.len(), 2);
    let mut store = Store::open(":memory:").unwrap();
    let owner = make_root(&mut store).expect("root session");
    let spawn = store
        .append(&owner, "agent_spawn", "{}", spawn_opts("running"))
        .unwrap();
    let _kid = make_child(&mut store, &owner, spawn.id, "worker", "w").expect("child session");
    let done = report(&mut store, &owner, spawn.id, "done");
    let after_opts = AppendOptions {
        job_ref: Some(spawn.id),
        ..Default::default()
    };
    let after = store.append(&owner, "context", "{}", after_opts).unwrap();
    store.flush().unwrap();
    let fresh = store.jobs_for_root(&owner).unwrap();
    assert_eq!(fresh.len(), 1, "{fresh:?}");
    assert_eq!(fresh[0].status, "done");
    assert_eq!(fresh[0].ended_ns, Some(done.ts_ns));
    assert_eq!(fresh[0].updated_ns, after.ts_ns);
    let fresh = rebuild_roundtrip(&mut store, &owner);
    assert_eq!(fresh.len(), 1);
}
