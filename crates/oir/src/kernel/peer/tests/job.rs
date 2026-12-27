//! Step 4 job tests: background ack/completion, store records,
//! peer_report injection with external usage, slot cap, kill-all.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::{fixture_command, record_path};
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::template::{PeerKind, PeerLoadError, PeerTemplate};
use crate::kernel::peer::{inject_completed_peer, kill_all_children};
use crate::kernel::store::{SessionOptions, Store};

fn job_template(record: &std::path::Path, extra: &[(&str, &str)]) -> PeerTemplate {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    env.insert(
        "FAKE_ACP_RECORD".to_owned(),
        record.to_string_lossy().into_owned(),
    );
    for (k, v) in extra {
        env.insert((*k).to_owned(), (*v).to_owned());
    }
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: fixture_command(),
        model: Some("gemini-helium-low".to_owned()),
        effort: None,
        mode: None,
        description: "fake agy".to_owned(),
        env,
        prompt: "role prompt".to_owned(),
    }
}

fn ctx_for(store: Store, parent: &str, template: PeerTemplate) -> PeerCtx {
    PeerCtx {
        store,
        parent_sid: parent.to_owned(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![template]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
        oir_host: None,
    }
}

async fn wait_injected(store: &Store, parent: &str) -> bool {
    for _ in 0..300 {
        if inject_completed_peer(store, parent) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

#[tokio::test(flavor = "current_thread")]
async fn peer_job_validation_errors() {
    let record = record_path("job-validation");
    let db = record_path("job-validation-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let mut ctx = ctx_for(store, &parent, job_template(&record, &[]));
    ctx.errors = Arc::new(vec![PeerLoadError {
        name: "broken".to_owned(),
        path: record.clone(),
        message: "peer template broken has unknown frontmatter key".to_owned(),
    }]);
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "x", "peer": "broken" }),
    )
    .await
    .expect_err("broken peer must error");
    assert!(err.contains("failed to parse"), "{err}");
    let err = crate::kernel::peer::call_tool(&ctx, "peer_prompt", &json!({ "task": "x" }))
        .await
        .expect_err("missing peer must error");
    assert!(err.contains("requires peer"), "{err}");
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "x", "job_id": "s_nope0" }),
    )
    .await
    .expect_err("unknown job must error");
    assert!(err.contains("unknown peer job"), "{err}");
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
    // Phase 1: ack -> completion -> peer_report injection.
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
        .find(|e| e.kind == "peer_report")
        .expect("peer_report event");
    let payload: Value = serde_json::from_str(&report_ev.payload).expect("payload");
    assert_eq!(payload["job_id"], job_id);
    assert_eq!(payload["status"], "completed");
    assert!(
        payload["report"]
            .as_str()
            .expect("report")
            .contains("first task")
    );
    assert!(
        payload["transcript_path"]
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
    tokio::time::sleep(Duration::from_millis(400)).await;
    let alive = std::process::Command::new("kill")
        .args(["-0", &pid])
        .status()
        .is_ok_and(|s| s.success());
    assert!(!alive, "fixture child {pid} must be gone after kill_all");
    for _ in 0..100 {
        if crate::kernel::peer::running_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = wait_injected(&store, &parent).await;
}
