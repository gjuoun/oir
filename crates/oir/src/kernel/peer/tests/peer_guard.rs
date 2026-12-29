//! fix3 guard tests: peer_steer rejects settling/timed_out and stopped
//! owners reject peer_prompt new/continue.

use std::time::{Duration, Instant};

use serde_json::json;

use super::job_gate;
use super::job_tests::{ctx_for, job_template};
use super::record_path;
use crate::kernel::peer::job::{JobEntry, lock_registry};
use crate::kernel::store::{SessionOptions, Store};

fn open(tag: &str) -> (Store, String) {
    let db = record_path(&format!("{tag}-db"));
    let store = Store::open(&db).expect("store");
    let parent = store
        .clone()
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    (store, parent)
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_steer_rejects_settling_and_timed_out() {
    let _gate = job_gate("peer-steer-settling");
    let (store, parent) = open("steer-settling");
    let ctx = ctx_for(
        store,
        &parent,
        job_template(&record_path("steer-settle"), &[]),
    );
    let job = "peer-guard-settling";
    {
        let mut reg = lock_registry();
        let generation = reg.generation;
        let touched = reg.seq + 100;
        reg.jobs.insert(
            job.to_owned(),
            JobEntry {
                peer: "agy".to_owned(),
                name: String::new(),
                parent_sid: parent.clone(),
                session: None,
                steer: None,
                running: true,
                cancel: None,
                queue: Vec::new(),
                touched,
                generation,
                timed_out: false,
                watcher_done: None,
                settling: true,
            },
        );
    }
    let err =
        crate::kernel::peer::call_tool(&ctx, "peer_steer", &json!({"task": "x", "job_id": job}))
            .await
            .expect_err("settling must reject steer");
    assert!(err.contains("is finishing"), "{err}");
    {
        let mut reg = lock_registry();
        let entry = reg.jobs.get_mut(job).expect("entry");
        entry.settling = false;
        entry.timed_out = true;
    }
    let err =
        crate::kernel::peer::call_tool(&ctx, "peer_steer", &json!({"task": "x", "job_id": job}))
            .await
            .expect_err("timed_out must reject steer");
    assert!(err.contains("is finishing"), "{err}");
    let queued = lock_registry().jobs.get(job).map_or(0, |e| e.queue.len());
    assert_eq!(queued, 0, "rejected steer must not queue");
    lock_registry().jobs.remove(job);
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_prompt_new_rejects_stopped_owner() {
    let _gate = job_gate("peer-stopped-new");
    let (store, parent) = open("stopped-new");
    let ctx = ctx_for(
        store,
        &parent,
        job_template(&record_path("stopped-new"), &[]),
    );
    crate::kernel::jobs::mark_owner_stopped(&parent);
    let res =
        crate::kernel::peer::call_tool(&ctx, "peer_prompt", &json!({"task": "x", "peer": "agy"}))
            .await;
    crate::kernel::jobs::clear_owner_stopped(&parent);
    let err = res.expect_err("stopped owner must not start a peer job");
    assert!(err.contains("stopped or inactive"), "{err}");
    assert!(
        lock_registry()
            .jobs
            .values()
            .all(|e| e.parent_sid != parent),
        "no JobEntry inserted for stopped owner"
    );
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_prompt_continue_rejects_stopped_owner() {
    let _gate = job_gate("peer-stopped-continue");
    let record = record_path("stopped-continue");
    let (store, parent) = open("stopped-continue");
    let ctx = ctx_for(store.clone(), &parent, job_template(&record, &[]));
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({"task": "first", "peer": "agy"}),
    )
    .await
    .expect("first ack");
    let job = serde_json::from_str::<serde_json::Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let idle = lock_registry()
            .jobs
            .get(&job)
            .is_some_and(|e| !e.running && e.session.is_some());
        if idle {
            break;
        }
        assert!(Instant::now() < deadline, "job never settled idle");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    crate::kernel::jobs::mark_owner_stopped(&parent);
    let res = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({"task": "again", "job_id": job}),
    )
    .await;
    crate::kernel::jobs::clear_owner_stopped(&parent);
    let err = res.expect_err("stopped owner must not continue a peer job");
    assert!(err.contains("stopped or inactive"), "{err}");
    {
        let reg = lock_registry();
        let entry = reg.jobs.get(&job).expect("entry");
        assert!(!entry.running);
        assert!(entry.session.is_some());
    }
    cleanup(&job);
}

fn cleanup(job: &str) {
    let entry = lock_registry().jobs.remove(job);
    if let Some(entry) = entry
        && let Some(session) = entry.session
    {
        session.kill_child();
    }
    crate::kernel::jobs::remove(job);
}
