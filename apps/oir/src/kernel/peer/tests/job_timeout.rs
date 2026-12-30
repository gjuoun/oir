//! Peer per-job timeout (OIR-180 Step 3): watcher cancels the running
//! turn, settles Cancelled/Timeout, and injects exactly one terminal report.

use std::time::Duration;

use serde_json::json;

use super::job_tests::{ctx_for, job_template};
use super::{job_gate, record_path};
use crate::kernel::jobs::{JobOutcome, JobState};
use crate::kernel::peer::inject_completed_peer;
use crate::kernel::store::{SessionOptions, Store};

async fn wait_injected(store: &Store, parent: &str) -> bool {
    for _ in 0..300 {
        if inject_completed_peer(store, parent).unwrap_or(false) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_timeout_cancels_turn_and_reports_single_timeout() {
    let _gate = job_gate("timeout");
    let record = record_path("job-timeout");
    let db = record_path("job-timeout-db");
    let store = Store::open(&db).expect("store");
    let parent = store
        .clone()
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let ctx = ctx_for(
        store.clone(),
        &parent,
        job_template(&record, &[("FAKE_ACP_DELAY_MS", "60000")]),
    );
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "slow turn", "peer": "agy", "timeout_ms": 250 }),
    )
    .await
    .expect("ack");
    let job_id = serde_json::from_str::<serde_json::Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    assert!(
        wait_injected(&store, &parent).await,
        "timeout report injected"
    );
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
    assert!(
        results[0].contains(r#"outcome="timeout""#),
        "{}",
        results[0]
    );
    let d = crate::kernel::jobs::get_for_owner(&parent, &job_id).expect("row");
    assert_eq!(d.state, JobState::Cancelled);
    assert_eq!(d.outcome, Some(JobOutcome::Timeout));
    assert!(crate::kernel::jobs::take_completed(&parent).is_empty());
    crate::kernel::jobs::remove(&job_id);
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_terminal_settle_kills_owned_notify_false_bash() {
    use crate::kernel::jobs::{JobKind, JobState};
    let _gate = job_gate("timeout-cleanup");
    let record = record_path("job-timeout-cleanup");
    let db = record_path("job-timeout-cleanup-db");
    let store = Store::open(&db).expect("store");
    let parent = store
        .clone()
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let gate = record_path("job-timeout-gate");
    let _ = std::fs::remove_file(&gate);
    let gate_s = gate.to_string_lossy().into_owned();
    let ctx = ctx_for(
        store.clone(),
        &parent,
        job_template(&record, &[("FAKE_ACP_GATE_FILE", &gate_s)]),
    );
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "slow turn", "peer": "agy" }),
    )
    .await
    .expect("ack");
    let job_id = serde_json::from_str::<serde_json::Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    let bash = crate::tools::shell::spawn_background(
        "printf bg; sleep 30",
        &std::env::temp_dir(),
        Some(job_id.clone()),
        false,
    )
    .expect("bash child");
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        if crate::kernel::jobs::get(&bash.id)
            .is_some_and(|d| d.owner_sid == job_id && d.state == JobState::Running)
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "bash row missing");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    std::fs::write(&gate, "go").expect("release gate");
    assert!(wait_injected(&store, &parent).await, "peer report injected");
    let row = crate::kernel::jobs::get(&bash.id).expect("bash row");
    assert_eq!(row.kind, JobKind::Bash);
    assert_eq!(
        row.state,
        JobState::Cancelled,
        "owned bash killed at settle"
    );
    assert_eq!(row.outcome, Some(crate::kernel::jobs::JobOutcome::Killed));
    let events = store.head_path(&parent).expect("events");
    assert_eq!(
        events
            .iter()
            .filter(|e| e.kind == "context" && e.payload.contains("<peer-result"))
            .count(),
        1,
        "exactly one peer report"
    );
    crate::kernel::jobs::remove(&job_id);
    crate::kernel::jobs::remove(&bash.id);
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_timeout_keeps_session_for_continue() {
    let _gate = job_gate("timeout-continue");
    let record = record_path("job-timeout-continue");
    let db = record_path("job-timeout-continue-db");
    let store = Store::open(&db).expect("store");
    let parent = store
        .clone()
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let ctx = ctx_for(
        store.clone(),
        &parent,
        job_template(&record, &[("FAKE_ACP_DELAY_MS", "60000")]),
    );
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "slow", "peer": "agy", "timeout_ms": 200 }),
    )
    .await
    .expect("ack");
    let job_id = serde_json::from_str::<serde_json::Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    assert!(
        wait_injected(&store, &parent).await,
        "timeout report injected"
    );
    let cont = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "again", "job_id": job_id }),
    )
    .await
    .expect("continue after timeout must work (session retained)");
    assert!(cont.contains("running"), "{cont}");
    {
        let mut reg = crate::kernel::peer::job::lock_registry();
        if let Some(entry) = reg.jobs.remove(&job_id)
            && let Some(session) = entry.session
        {
            session.kill_child();
        }
    }
    crate::kernel::jobs::remove(&job_id);
}

#[test]
fn peer_rejects_huge_timeout_ms() {
    let err = crate::kernel::peer::job::timeout_arg(&json!({"timeout_ms": u64::MAX}))
        .expect_err("huge timeout must be rejected");
    assert!(err.contains("within bounds"), "{err}");
}
