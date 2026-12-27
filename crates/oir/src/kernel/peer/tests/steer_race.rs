//! Steer/continue races and post-cancel status overrides for oir peers.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::record_path;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::oir::{
    OirHost, OirPeerSession, OirTurnFuture, OirTurnOutcome, OirTurnRequest,
};
use crate::kernel::peer::template::{PeerKind, PeerTemplate};
use crate::kernel::store::{SessionOptions, Store};

pub(super) fn oir_template() -> PeerTemplate {
    PeerTemplate {
        name: "deep".to_owned(),
        kind: PeerKind::Oir,
        command: Vec::new(),
        model: None,
        effort: None,
        mode: None,
        description: "deep".to_owned(),
        env: std::collections::BTreeMap::new(),
        prompt: "you are a reviewer".to_owned(),
    }
}

pub(super) fn completed_outcome(request: &OirTurnRequest, status: &str) -> OirTurnOutcome {
    OirTurnOutcome {
        session_id: request.session_id.clone(),
        status: status.to_owned(),
        stop_reason: status.to_owned(),
        report: "ok".to_owned(),
        usage: json!({
            "input_tokens": 1,
            "output_tokens": 1,
            "cache_read_tokens": 0,
            "cache_write_tokens": 0,
            "external": true,
        }),
        transcript: Vec::new(),
    }
}

/// Host that stays running until released; its steer simulates a
/// shutdown landing inside the unlocked host.steer call.
struct KillingSteerHost {
    release: Arc<tokio::sync::Notify>,
}

impl OirHost for KillingSteerHost {
    fn run_turn(&self, request: OirTurnRequest, cancel: CancellationToken) -> OirTurnFuture {
        let release = Arc::clone(&self.release);
        Box::pin(async move {
            let status = tokio::select! {
                () = cancel.cancelled() => "cancelled",
                () = release.notified() => "completed",
            };
            Ok(completed_outcome(&request, status))
        })
    }

    fn steer(&self, _session_id: &str, _text: &str) -> Result<bool, String> {
        // Simulate a shutdown bumping the generation mid-steer without
        // killing other tests' live children (tests run in parallel).
        crate::kernel::peer::job::lock_registry().generation += 1;
        Ok(false)
    }
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_steer_fallback_rechecks_after_shutdown() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let db = record_path("steer-race-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let release = Arc::new(tokio::sync::Notify::new());
    let host = Arc::new(KillingSteerHost {
        release: Arc::clone(&release),
    });
    let ctx = PeerCtx {
        store: store.clone(),
        parent_sid: parent.clone(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![oir_template()]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
        oir_host: Some(host),
    };
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "first", "peer": "deep" }),
    )
    .await
    .expect("ack");
    let job_id = serde_json::from_str::<serde_json::Value>(&ack).expect("json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "task": "late", "job_id": job_id }),
    )
    .await
    .expect_err("steer after shutdown must error, not queue");
    assert!(
        err.contains("shutdown") || err.contains("no longer running"),
        "{err}"
    );
    let queued = crate::kernel::peer::job::lock_registry()
        .jobs
        .get(&job_id)
        .map_or(0, |e| e.queue.len());
    assert_eq!(queued, 0, "steer must not be queued on a stale job");
    release.notify_waiters();
    for _ in 0..100 {
        if crate::kernel::peer::running_count() == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// Host that cancels its own token and still reports completed.
struct SelfCancelHost {
    requests: Mutex<Vec<OirTurnRequest>>,
}

impl OirHost for SelfCancelHost {
    fn run_turn(&self, request: OirTurnRequest, cancel: CancellationToken) -> OirTurnFuture {
        self.requests.lock().unwrap().push(request.clone());
        Box::pin(async move {
            cancel.cancel();
            Ok(completed_outcome(&request, "completed"))
        })
    }

    fn steer(&self, _session_id: &str, _text: &str) -> Result<bool, String> {
        Ok(false)
    }
}

#[tokio::test(flavor = "current_thread")]
async fn oir_peer_post_turn_cancel_overrides_completed() {
    let host = Arc::new(SelfCancelHost {
        requests: Mutex::new(Vec::new()),
    });
    let path = record_path("post-cancel").with_extension("transcript.jsonl");
    let mut session = OirPeerSession::new(
        host.clone(),
        oir_template(),
        std::env::temp_dir(),
        "s_peer1".to_owned(),
        path,
    );
    let out = session
        .prompt_task("work", &CancellationToken::new())
        .await
        .expect("prompt");
    assert_eq!(out.status, "cancelled");
    assert_eq!(out.stop_reason, "cancelled");
    // greeted stays false: the next prompt still carries the role prompt.
    let _ = session
        .prompt_task("again", &CancellationToken::new())
        .await
        .expect("second prompt");
    let requests = host.requests.lock().unwrap();
    assert_eq!(requests.len(), 2);
    assert!(
        requests[1].prompt.contains("you are a reviewer"),
        "{:?}",
        requests[1].prompt
    );
}
