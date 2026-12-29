//! Cross-session denial for peer job controls (split for the 300-line gate).

use super::job_tests::{ctx_for, job_template, wait_injected};
use super::record_path;
use serde_json::{Value, json};
use std::time::Duration;

use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::kill_all_children;
use crate::kernel::store::{SessionOptions, Store};

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_job_cross_session_denied() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-cross");
    let db = record_path("job-cross-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let slow = job_template(&record, &[("FAKE_ACP_DELAY_MS", "2000")]);
    let ctx = ctx_for(store.clone(), &parent, slow);
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "own job", "peer": "agy" }),
    )
    .await
    .expect("prompt ack");
    let job_id = serde_json::from_str::<Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    let other = PeerCtx {
        parent_sid: "someone-else".to_owned(),
        ..ctx_for(store.clone(), &parent, job_template(&record, &[]))
    };
    for (tool, input) in [
        ("peer_steer", json!({ "task": "hijack", "job_id": job_id })),
        ("peer_kill", json!({ "job_id": job_id })),
        ("peer_prompt", json!({ "task": "hijack", "job_id": job_id })),
    ] {
        let err = crate::kernel::peer::call_tool(&other, tool, &input)
            .await
            .expect_err("cross-session call must error");
        assert!(err.contains("another session"), "{tool}: {err}");
    }
    kill_all_children();
    for _ in 0..100 {
        if crate::kernel::peer::running_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = wait_injected(&store, &parent).await;
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_job_background_slots_and_kill_all() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-main");
    let db = record_path("job-main-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    // Phase 1: ack -> completion -> peer-result context injection.
    let ctx = ctx_for(store.clone(), &parent, job_template(&record, &[]));
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "first task", "peer": "agy" }),
    )
    .await
    .expect("prompt ack");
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
    assert!(
        payload["text"]
            .as_str()
            .expect("report text")
            .contains("<peer-result job-id=")
    );
    assert!(
        payload["text"]
            .as_str()
            .expect("report text")
            .contains("first task")
    );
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
    assert!(
        job_events.iter().any(|e| e.kind == "peer_turn"),
        "{job_events:?}"
    );
    // Phase 2: slot cap rejects the fifth concurrent prompt.
    let slow = job_template(&record, &[("FAKE_ACP_DELAY_MS", "3000")]);
    let ctx = ctx_for(store.clone(), &parent, slow);
    for i in 0..4 {
        crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": format!("slow {i}"), "peer": "agy" }),
        )
        .await
        .expect("slot prompt");
    }
    assert_eq!(crate::kernel::peer::running_count(), 4);
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "one too many", "peer": "agy" }),
    )
    .await
    .expect_err("fifth prompt must be rejected");
    assert!(err.contains("peer limit"), "{err}");
    kill_all_children();
    for _ in 0..100 {
        if crate::kernel::peer::running_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(crate::kernel::peer::running_count(), 0);
    let _ = wait_injected(&store, &parent).await;
    // Phase 3: kill-all removes the fixture child process.
    let pidfile = record_path("job-pid");
    let pid_text = pidfile.to_string_lossy().into_owned();
    let slow = job_template(
        &record,
        &[
            ("FAKE_ACP_DELAY_MS", "3000"),
            ("FAKE_ACP_PIDFILE", &pid_text),
        ],
    );
    let ctx = ctx_for(store.clone(), &parent, slow);
    crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "pid job", "peer": "agy" }),
    )
    .await
    .expect("pid prompt");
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
    for _ in 0..100 {
        if crate::kernel::peer::running_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = wait_injected(&store, &parent).await;
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_final_settle_parent_pending_wake_and_row_done() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-final-settle");
    let db = record_path("job-final-settle-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let ctx = ctx_for(store.clone(), &parent, job_template(&record, &[]));
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "settle task", "peer": "agy" }),
    )
    .await
    .expect("prompt ack");
    let job_id = serde_json::from_str::<Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let row_done = crate::kernel::jobs::get(&job_id)
            .is_some_and(|d| d.state == crate::kernel::jobs::JobState::Done);
        let pending =
            crate::kernel::jobs::wake_state(&parent) == crate::kernel::jobs::WakeCheck::PendingWake;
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
    assert_eq!(
        crate::kernel::jobs::wake_state(&parent),
        crate::kernel::jobs::WakeCheck::Quiescent
    );
    crate::kernel::jobs::remove(&job_id);
}
