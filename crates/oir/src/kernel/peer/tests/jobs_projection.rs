//! Jobs-projection wiring (OIR-188 Step 4): peer spawn records a
//! running row under the owner, and report injection normalizes the
//! raw peer status into the terminal vocabulary (completed -> done).

use std::collections::BTreeMap;
use std::sync::Arc;

use super::super::job::{CompletedPeer, lock_registry};
use super::fixture_command;
use crate::kernel::peer::inject_completed_peer;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::template::{PeerKind, PeerTemplate};
use crate::kernel::store::{SessionOptions, Store};

fn peer_template() -> PeerTemplate {
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: fixture_command(),
        model: None,
        effort: None,
        mode: None,
        description: "fake".to_owned(),
        env: BTreeMap::new(),
        prompt: "role".to_owned(),
    }
}

#[test]
fn jobs_peer_spawn_then_report_done_with_ended() {
    let _gate = super::job_gate("jobs-peer");
    let db = super::record_path("jobs-peer-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let owner = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("owner");
    let job_id = "s_peerjob1";
    let ctx = PeerCtx {
        store: store.clone(),
        parent_sid: owner.clone(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![peer_template()]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
    };
    let template = peer_template();
    crate::kernel::peer::job_start::record_started(
        &ctx,
        job_id,
        &template,
        &std::env::temp_dir(),
        "p1",
    )
    .expect("record_started");
    store_mut.flush().expect("flush spawn");
    let jobs = store.jobs_for_root(&owner).expect("jobs");
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].status, "running", "unreported job still running");
    assert_eq!(jobs[0].ended_ns, None);
    assert_eq!(jobs[0].parent_session, owner);
    assert_eq!(jobs[0].session_id.as_deref(), Some(job_id));

    {
        let mut reg = lock_registry();
        reg.completed.push(CompletedPeer {
            parent_sid: owner.clone(),
            job_id: job_id.to_owned(),
            peer: "agy".to_owned(),
            status: "completed".to_owned(),
            name: "p1".to_owned(),
            outcome: crate::kernel::jobs::JobOutcome::Ok,
            report: "done report".to_owned(),
            transcript_path: String::new(),
            usage: serde_json::json!({}),
            wake: false,
        });
    }
    assert!(inject_completed_peer(&store, &owner).expect("inject"));
    store_mut.flush().expect("flush report");
    let jobs = store.jobs_for_root(&owner).expect("jobs");
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].status, "done", "completed must normalize to done");
    assert!(jobs[0].ended_ns.is_some(), "ended_ns set: {jobs:?}");
    assert_eq!(jobs[0].parent_session, owner);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", db.display()));
    }
}
