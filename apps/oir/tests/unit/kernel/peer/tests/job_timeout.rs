//! Peer per-job timeout (OIR-180 Step 3): watcher cancels the running
use super::{
    ack_job, ctx_delay, ctx_for, job_gate, prompt, prompt_ok, record_path, remove_job,
    store_parent, wait_injected,
};
use crate::kernel::jobs::{
    JobKind, JobOutcome, JobState, clear_owner_stopped, get, get_for_owner, mark_owner_stopped,
    remove, take_completed,
};
use crate::kernel::peer::call_tool;
use crate::kernel::peer::job::{JobEntry, lock_registry};
use serde_json::json;
use std::time::{Duration, Instant};
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_timeout_cancels_turn_and_reports_single_timeout() {
    let _gate = job_gate("timeout");
    let record = record_path("job-timeout");
    let (store, parent) = store_parent("job-timeout-db").expect("store");
    let ctx = ctx_delay(store.clone(), &parent, &record, "60000");
    let ack = prompt(
        &ctx,
        json!({"task": "slow turn", "peer": "agy", "timeout_ms": 3000}),
    )
    .await
    .expect("ack");
    let job_id = ack_job(&ack);
    let __a = wait_injected(&store, &parent).await;
    assert!(__a, "timeout report injected");
    let events = store.head_path(&parent).expect("parent events");
    let results: Vec<String> = events
        .iter()
        .filter(|e| e.kind == "context" && e.payload.contains("<peer-result"))
        .map(|e| {
            serde_json::from_str::<serde_json::Value>(&e.payload).expect("payload")["text"]
                .as_str()
                .expect("text")
                .to_owned()
        })
        .collect();
    assert_eq!(results.len(), 1, "exactly one terminal report: {results:?}");
    let __a = results[0].contains(r#"outcome="timeout""#);
    assert!(__a, "{}", results[0]);
    let d = get_for_owner(&parent, &job_id).expect("row");
    assert_eq!(d.state, JobState::Cancelled);
    assert_eq!(d.outcome, Some(JobOutcome::Timeout));
    assert!(take_completed(&parent).is_empty());
    remove(&job_id);
    let record = record_path("job-timeout-continue");
    let (store, parent) = store_parent("job-timeout-continue-db").expect("store");
    let ctx = ctx_delay(store.clone(), &parent, &record, "60000");
    let ack = prompt(
        &ctx,
        json!({"task": "slow", "peer": "agy", "timeout_ms": 3000}),
    )
    .await
    .expect("ack");
    let job_id = ack_job(&ack);
    let __a = wait_injected(&store, &parent).await;
    assert!(__a, "timeout report injected");
    let __g0 = prompt(&ctx, json!({ "task": "again", "job_id": job_id })).await;
    let cont = __g0.expect("continue after timeout must work (session retained)");
    assert!(cont.contains("running"), "{cont}");
    remove_job(&job_id);
    remove(&job_id);
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_terminal_settle_kills_owned_notify_false_bash() {
    let _gate = job_gate("timeout-cleanup");
    let record = record_path("job-timeout-cleanup");
    let (store, parent) = store_parent("job-timeout-cleanup-db").expect("store");
    let gate = record_path("job-timeout-gate");
    let _ = std::fs::remove_file(&gate);
    let gate_s = gate.to_string_lossy().into_owned();
    let __a0 = store.clone();
    let __a1 = &parent;
    let ctx = ctx_for(__a0, __a1, &record, 4, &[("FAKE_ACP_GATE_FILE", &gate_s)]);
    let ack = prompt_ok(&ctx, "slow turn").await;
    let job_id = ack_job(&ack);
    let bash = crate::tools::shell::spawn_background(
        "printf bg; sleep 30",
        &std::env::temp_dir(),
        Some(job_id.clone()),
        false,
    )
    .expect("bash child");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if get(&bash.id).is_some_and(|d| d.owner_sid == job_id && d.state == JobState::Running) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "bash row missing");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    std::fs::write(&gate, "go").expect("release gate");
    assert!(wait_injected(&store, &parent).await, "peer report injected");
    let row = get(&bash.id).expect("bash row");
    assert_eq!(row.kind, JobKind::Bash);
    let __m = "owned bash killed at settle";
    assert_eq!(row.state, JobState::Cancelled, "{__m}");
    assert_eq!(row.outcome, Some(JobOutcome::Killed));
    let events = store.head_path(&parent).expect("events");
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind == "context" && e.payload.contains("<peer-result"))
            .count(),
        1,
        "exactly one peer report"
    );
    remove(&job_id);
    remove(&bash.id);
}
#[test]
fn peer_rejects_huge_timeout_ms() {
    let err = crate::kernel::peer::job::timeout_arg(&json!({"timeout_ms": u64::MAX}))
        .expect_err("huge timeout must be rejected");
    assert!(err.contains("within bounds"), "{err}");
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_steer_rejects_settling_and_timed_out() {
    let _gate = job_gate("peer-steer-settling");
    let (store, parent) = store_parent("steer-settling-db").expect("store");
    let ctx = ctx_for(store, &parent, &record_path("steer-settle"), 4, &[]);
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
    let err = call_tool(&ctx, "peer_steer", &json!({"task": "x", "job_id": job}))
        .await
        .expect_err("settling must reject steer");
    assert!(err.contains("is finishing"), "{err}");
    {
        let mut reg = lock_registry();
        let entry = reg.jobs.get_mut(job).expect("entry");
        entry.settling = false;
        entry.timed_out = true;
    }
    let err = call_tool(&ctx, "peer_steer", &json!({"task": "x", "job_id": job}))
        .await
        .expect_err("timed_out must reject steer");
    assert!(err.contains("is finishing"), "{err}");
    let queued = lock_registry().jobs.get(job).map_or(0, |e| e.queue.len());
    assert_eq!(queued, 0, "rejected steer must not queue");
    lock_registry().jobs.remove(job);
    let (store, parent) = store_parent("stopped-new-db").expect("store");
    let ctx = ctx_for(store, &parent, &record_path("stopped-new"), 4, &[]);
    mark_owner_stopped(&parent);
    let res = prompt(&ctx, json!({"task": "x", "peer": "agy"})).await;
    clear_owner_stopped(&parent);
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
    let (store, parent) = store_parent("stopped-continue-db").expect("store");
    let ctx = ctx_for(store.clone(), &parent, &record, 4, &[]);
    let ack = prompt(&ctx, json!({"task": "first", "peer": "agy"}))
        .await
        .expect("first ack");
    let job = ack_job(&ack);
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
    mark_owner_stopped(&parent);
    let res = prompt(&ctx, json!({"task": "again", "job_id": job})).await;
    clear_owner_stopped(&parent);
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
    super::remove_job(job);
    crate::kernel::jobs::remove(job);
}
