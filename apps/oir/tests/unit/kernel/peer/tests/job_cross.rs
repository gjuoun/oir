//! Cross-session denial for peer job controls (split for the 300-line gate).
use super::{
    ack_job, ctx_delay, ctx_for, prompt, prompt_ok, record_path, store_parent, wait_injected,
};
use crate::kernel::jobs::{JobState, WakeCheck, get, remove, wake_state};
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::{call_tool, kill_all_children, running_count};
use crate::kernel::store::Store;
use serde_json::{Value, json};
use std::time::Duration;
/// Wait for every running peer to finish and drain any completion.
async fn settle_all(store: &Store, parent: &str) {
    for _ in 0..100 {
        if running_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = wait_injected(store, parent).await;
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_job_cross_session_denied() {
    let _gate = super::job_gate("gate");
    let record = record_path("job-cross");
    let store = Store::open(record_path("job-cross-db")).expect("store");
    let parent = super::parent_session(&store);
    let ctx = ctx_delay(store.clone(), &parent, &record, "2000");
    let ack = prompt_ok(&ctx, "own job").await;
    let job_id = ack_job(&ack);
    let other = PeerCtx {
        parent_sid: "someone-else".to_owned(),
        ..ctx_for(store.clone(), &parent, &record, 4, &[])
    };
    for (tool, input) in [
        ("peer_steer", json!({ "task": "hijack", "job_id": job_id })),
        ("peer_kill", json!({ "job_id": job_id })),
        ("peer_prompt", json!({ "task": "hijack", "job_id": job_id })),
    ] {
        let __c1 = call_tool(&other, tool, &input).await;
        let err = __c1.expect_err("cross-session call must error");
        assert!(err.contains("another session"), "{tool}: {err}");
    }
    kill_all_children();
    settle_all(&store, &parent).await;
    let record = record_path("job-main");
    let (store, parent) = store_parent("job-main-db").expect("store");
    // Phase 1: ack -> completion -> peer-result context injection.
    let ctx = ctx_for(store.clone(), &parent, &record, 4, &[]);
    let ack = prompt_ok(&ctx, "first task").await;
    let ack_json: Value = serde_json::from_str(&ack).expect("ack json");
    let job_id = ack_json["job_id"].as_str().expect("job_id").to_owned();
    assert!(job_id.starts_with("s_"), "{ack}");
    assert_eq!(ack_json["status"], "running");
    assert_eq!(ack_json["peer"], "agy");
    assert!(wait_injected(&store, &parent).await, "completion injected");
    let events = store.head_path(&parent).expect("parent events");
    let report_ev = events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<peer-result"))
        .expect("peer-result context event");
    let payload: Value = serde_json::from_str(&report_ev.payload).expect("payload");
    assert_eq!(payload["job_id"], job_id);
    assert_eq!(payload["outcome"], "ok");
    let text = payload["text"].as_str().expect("report text");
    assert!(text.contains("<peer-result job-id="));
    assert!(text.contains("first task"));
    assert!(
        payload["path"]
            .as_str()
            .expect("path")
            .contains("transcript")
    );
    assert_eq!(payload["usage"]["external"], true);
    assert_eq!(report_ev.tokens_in, 0);
    assert_eq!(report_ev.tokens_out, 0);
    assert!(report_ev.tainted);
    assert!(store.get_session(&job_id).expect("job session").is_some());
    let job_events = store.head_path(&job_id).expect("job events");
    let __a = job_events.iter().any(|e| e.kind == "peer_turn");
    assert!(__a, "{job_events:?}");
    // Phase 2: slot cap rejects the fifth concurrent prompt.
    let ctx = ctx_delay(store.clone(), &parent, &record, "3000");
    for i in 0..4 {
        prompt(&ctx, json!({ "task": format!("slow {i}"), "peer": "agy" }))
            .await
            .expect("slot prompt");
    }
    assert_eq!(running_count(), 4);
    let __g0 = prompt(&ctx, json!({ "task": "one too many", "peer": "agy" })).await;
    let err = __g0.expect_err("fifth prompt must be rejected");
    assert!(err.contains("peer limit"), "{err}");
    kill_all_children();
    for _ in 0..100 {
        if running_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(running_count(), 0);
    let _ = wait_injected(&store, &parent).await;
    // Phase 3: kill-all removes the fixture child process.
    let pidfile = record_path("job-pid");
    let pid_text = pidfile.to_string_lossy().into_owned();
    let ctx = ctx_for(
        store.clone(),
        &parent,
        &record,
        4,
        &[
            ("FAKE_ACP_DELAY_MS", "3000"),
            ("FAKE_ACP_PIDFILE", &pid_text),
        ],
    );
    prompt_ok(&ctx, "pid job").await;
    let mut pid = String::new();
    for _ in 0..100 {
        if let Ok(text) = std::fs::read_to_string(&pidfile) {
            pid = text.trim().to_owned();
            if !pid.is_empty() {
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(!pid.is_empty(), "fixture pidfile written");
    kill_all_children();
    let mut alive = true;
    for _ in 0..100 {
        alive = std::process::Command::new("kill")
            .args(["-0", &pid])
            .status()
            .is_ok_and(|s| s.success());
        if !alive {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!alive, "fixture child {pid} must be gone after kill_all");
    settle_all(&store, &parent).await;
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_final_settle_parent_pending_wake_and_row_done() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-final-settle");
    let (store, parent) = store_parent("job-final-settle-db").expect("store");
    let ctx = ctx_for(store.clone(), &parent, &record, 4, &[]);
    let ack = prompt_ok(&ctx, "settle task").await;
    let job_id = ack_job(&ack);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let row_done = get(&job_id).is_some_and(|d| d.state == JobState::Done);
        let pending = wake_state(&parent) == WakeCheck::PendingWake;
        if row_done && pending {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "final settle never landed: done={row_done} pending={pending}"
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(wait_injected(&store, &parent).await, "completion injected");
    assert_eq!(wake_state(&parent), WakeCheck::Quiescent);
    remove(&job_id);
}
