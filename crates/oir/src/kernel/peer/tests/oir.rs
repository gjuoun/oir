//! `type: oir` peer job tests driven by a fake OirHost (no network,
//! no real session turns): first-prompt role prepend, job/session id
//! sharing, steer routing, kill cancellation, missing-host error.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::template::{PeerKind, PeerTemplate};
use crate::kernel::peer::{
    OirHost, OirTurnFuture, OirTurnOutcome, OirTurnRequest, inject_completed_peer,
};
use crate::kernel::store::{SessionOptions, Store};

use super::record_path;

fn oir_template() -> PeerTemplate {
    PeerTemplate {
        name: "deep".to_owned(),
        kind: PeerKind::Oir,
        command: Vec::new(),
        model: Some("group/flash".to_owned()),
        effort: Some("high".to_owned()),
        mode: None,
        description: "a deep reviewer".to_owned(),
        workdir: None,
        env: BTreeMap::new(),
        prompt: "you review diffs".to_owned(),
    }
}

fn outcome(request: &OirTurnRequest, status: &str) -> OirTurnOutcome {
    OirTurnOutcome {
        session_id: request.session_id.clone(),
        status: status.to_owned(),
        stop_reason: if status == "cancelled" {
            "cancelled"
        } else {
            "stop"
        }
        .to_owned(),
        report: format!("answer to {}", request.prompt),
        usage: json!({
            "input_tokens": 3,
            "output_tokens": 2,
            "cache_read_tokens": 0,
            "cache_write_tokens": 0,
            "external": true,
        }),
        transcript: vec![json!({ "type": "result", "status": status }).to_string()],
    }
}

struct FakeOirHost {
    requests: Mutex<Vec<OirTurnRequest>>,
    steered: Mutex<Vec<(String, String)>>,
    calls: AtomicUsize,
}

impl OirHost for FakeOirHost {
    fn run_turn(&self, request: OirTurnRequest, _cancel: CancellationToken) -> OirTurnFuture {
        self.requests.lock().unwrap().push(request.clone());
        self.calls.fetch_add(1, Ordering::SeqCst);
        Box::pin(async move { Ok(outcome(&request, "completed")) })
    }

    fn steer(&self, session_id: &str, text: &str) -> Result<bool, String> {
        self.steered
            .lock()
            .unwrap()
            .push((session_id.to_owned(), text.to_owned()));
        Ok(true)
    }
}

struct SlowOirHost {
    release: Arc<tokio::sync::Notify>,
    steered: Mutex<Vec<(String, String)>>,
}

impl OirHost for SlowOirHost {
    fn run_turn(&self, request: OirTurnRequest, cancel: CancellationToken) -> OirTurnFuture {
        let release = Arc::clone(&self.release);
        Box::pin(async move {
            let status = tokio::select! {
                () = cancel.cancelled() => "cancelled",
                () = release.notified() => "completed",
            };
            Ok(outcome(&request, status))
        })
    }

    fn steer(&self, session_id: &str, text: &str) -> Result<bool, String> {
        self.steered
            .lock()
            .unwrap()
            .push((session_id.to_owned(), text.to_owned()));
        Ok(true)
    }
}

fn fixture(tag: &str, host: Option<Arc<dyn OirHost>>) -> (Store, String, PeerCtx) {
    let db = record_path(&format!("{tag}-db"));
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let ctx = PeerCtx {
        store: store.clone(),
        parent_sid: parent.clone(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![oir_template()]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
        oir_host: host,
    };
    (store, parent, ctx)
}

async fn wait_injected(store: &Store, parent: &str) -> bool {
    for _ in 0..300 {
        if inject_completed_peer(store, parent).unwrap_or(false) {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    false
}

fn report_payloads(store: &Store, parent: &str) -> Vec<Value> {
    store
        .head_path(parent)
        .expect("parent events")
        .iter()
        .filter(|e| e.kind == "peer_report")
        .map(|e| serde_json::from_str(&e.payload).expect("payload"))
        .collect()
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn oir_peer_job_runs_and_continues_same_session() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let host = Arc::new(FakeOirHost {
        requests: Mutex::new(Vec::new()),
        steered: Mutex::new(Vec::new()),
        calls: AtomicUsize::new(0),
    });
    let (store, parent, ctx) = fixture("oir-job", Some(host.clone()));
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "review this", "peer": "deep" }),
    )
    .await
    .expect("prompt ack");
    let ack: Value = serde_json::from_str(&ack).expect("ack json");
    let job_id = ack["job_id"].as_str().expect("job_id").to_owned();
    assert_eq!(ack["peer"], "deep");
    assert_eq!(ack["status"], "running");
    assert!(wait_injected(&store, &parent).await, "first turn injected");
    let payloads = report_payloads(&store, &parent);
    assert_eq!(payloads.len(), 1);
    assert_eq!(payloads[0]["job_id"], job_id);
    assert_eq!(payloads[0]["status"], "completed");
    assert_eq!(payloads[0]["usage"]["external"], true);
    let report = payloads[0]["report"].as_str().expect("report");
    assert!(report.contains("you review diffs"), "{report}");
    assert!(report.contains("review this"), "{report}");
    // The peer session is a root session keyed by the job id.
    let session = store.get_session(&job_id).expect("job session");
    let session = session.expect("job session record");
    assert_eq!(session.parent_session, "");
    assert_eq!(session.agent, "peer:deep");
    // Continuing the job reuses the same oir session id and sends only
    // the new task (the role prompt goes with the first turn only).
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "job_id": job_id, "task": "follow up" }),
    )
    .await
    .expect("continue ack");
    assert!(ack.contains(&job_id), "{ack}");
    assert!(wait_injected(&store, &parent).await, "second turn injected");
    let requests = host.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].session_id, job_id);
    assert_eq!(requests[1].session_id, job_id);
    assert_eq!(requests[0].model.as_deref(), Some("group/flash"));
    assert_eq!(requests[0].effort.as_deref(), Some("high"));
    assert_eq!(requests[1].prompt, "follow up");
    assert_eq!(requests[0].cwd, std::env::temp_dir());
    // Transcript lines were appended to the job transcript file.
    let path = crate::kernel::peer::job::transcript_path_for(&job_id);
    let text = std::fs::read_to_string(&path).expect("transcript file");
    assert!(text.contains("\"type\":\"result\""), "{text}");
    let _ = std::fs::remove_file(path);
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn oir_peer_steer_reaches_host_and_kill_cancels() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let release = Arc::new(tokio::sync::Notify::new());
    let host = Arc::new(SlowOirHost {
        release: Arc::clone(&release),
        steered: Mutex::new(Vec::new()),
    });
    let (store, parent, ctx) = fixture("oir-steer", Some(host.clone()));
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "slow task", "peer": "deep" }),
    )
    .await
    .expect("prompt ack");
    let ack: Value = serde_json::from_str(&ack).expect("ack json");
    let job_id = ack["job_id"].as_str().expect("job_id").to_owned();
    let steer = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "job_id": job_id, "task": "narrow it down" }),
    )
    .await
    .expect("steer ack");
    assert!(!steer.contains("fallback"), "{steer}");
    {
        let steered = host.steered.lock().unwrap();
        assert_eq!(steered.len(), 1);
        assert_eq!(steered[0].0, job_id);
        assert_eq!(steered[0].1, "narrow it down");
    }
    release.notify_one();
    assert!(wait_injected(&store, &parent).await, "turn injected");
    assert_eq!(report_payloads(&store, &parent)[0]["status"], "completed");
    // Second job: peer_kill cancels the running turn.
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "another slow task", "peer": "deep" }),
    )
    .await
    .expect("prompt ack");
    let ack: Value = serde_json::from_str(&ack).expect("ack json");
    let job_id = ack["job_id"].as_str().expect("job_id").to_owned();
    let kill = crate::kernel::peer::call_tool(&ctx, "peer_kill", &json!({ "job_id": job_id }))
        .await
        .expect("kill ack");
    assert!(kill.contains("cancelled"), "{kill}");
    assert!(wait_injected(&store, &parent).await, "cancelled injected");
    let payloads = report_payloads(&store, &parent);
    assert_eq!(payloads[1]["status"], "cancelled");
    let _ = std::fs::remove_file(crate::kernel::peer::job::transcript_path_for(&job_id));
    let _ = std::fs::remove_file(crate::kernel::peer::job::transcript_path_for(
        payloads[0]["job_id"].as_str().unwrap_or(""),
    ));
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn oir_peer_without_host_errors() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_store, _parent, ctx) = fixture("oir-nohost", None);
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "x", "peer": "deep" }),
    )
    .await
    .expect_err("type oir without host must error");
    assert!(err.contains("no oir peer host"), "{err}");
}
