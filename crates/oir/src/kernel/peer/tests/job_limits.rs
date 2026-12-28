//! Parallel-limit and shutdown-generation checks for continuing and
//! steering oir peer jobs (split from steer_race.rs for the 300-line gate).

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::record_path;
use super::steer_race::{completed_outcome, oir_template};
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::oir::{OirHost, OirTurnFuture, OirTurnRequest};
use crate::kernel::store::{SessionOptions, Store};

/// Host whose turn ignores cancellation and waits for release.
struct HoldHost {
    release: Arc<tokio::sync::Notify>,
    started: Arc<tokio::sync::Notify>,
}

impl OirHost for HoldHost {
    fn run_turn(&self, request: OirTurnRequest, _cancel: CancellationToken) -> OirTurnFuture {
        let release = Arc::clone(&self.release);
        let started = Arc::clone(&self.started);
        Box::pin(async move {
            started.notify_one();
            release.notified().await;
            Ok(completed_outcome(&request, "completed"))
        })
    }

    fn steer(&self, _session_id: &str, _text: &str) -> Result<bool, String> {
        Ok(true)
    }
}

async fn wait_idle(job_id: &str) {
    for _ in 0..300 {
        let idle = crate::kernel::peer::job::lock_registry()
            .jobs
            .get(job_id)
            .is_some_and(|e| !e.running);
        if idle {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("job {job_id} did not settle");
}

fn hold_ctx(
    name: &str,
    max_parallel: u32,
) -> (PeerCtx, Arc<tokio::sync::Notify>, Arc<tokio::sync::Notify>) {
    let db = record_path(&format!("hold-db-{name}"));
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let release = Arc::new(tokio::sync::Notify::new());
    let started = Arc::new(tokio::sync::Notify::new());
    let host = Arc::new(HoldHost {
        release: Arc::clone(&release),
        started: Arc::clone(&started),
    });
    let ctx = PeerCtx {
        store,
        parent_sid: parent,
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![oir_template()]),
        errors: Arc::new(Vec::new()),
        max_parallel,
        oir_host: Some(host),
    };
    (ctx, release, started)
}

fn ack_job(ack: &str) -> String {
    serde_json::from_str::<serde_json::Value>(ack).expect("json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned()
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn continue_job_respects_parallel_limit() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (ctx, release, started) = hold_ctx("limit", 1);
    let job_a = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "a", "peer": "deep" }),
        )
        .await
        .expect("job a"),
    );
    started.notified().await;
    release.notify_one();
    wait_idle(&job_a).await;
    let job_b = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "b", "peer": "deep" }),
        )
        .await
        .expect("job b"),
    );
    started.notified().await;
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "a2", "job_id": job_a }),
    )
    .await
    .expect_err("continuing an idle job must respect peer_max_parallel");
    assert!(err.contains("peer limit reached"), "{err}");
    release.notify_waiters();
    wait_idle(&job_a).await;
    wait_idle(&job_b).await;
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_steer_rejects_job_stopped_by_shutdown() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (ctx, release, started) = hold_ctx("shutdown", 4);
    let job = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "a", "peer": "deep" }),
        )
        .await
        .expect("job"),
    );
    started.notified().await;
    // Shutdown clears the oir handle and bumps the generation while the
    // turn is still settling (running stays true); mutate the registry
    // directly so parallel tests' live ACP children are not killed.
    {
        let mut reg = crate::kernel::peer::job::lock_registry();
        reg.generation += 1;
        if let Some(entry) = reg.jobs.get_mut(&job) {
            entry.cancel = None;
            entry.steer = None;
            entry.queue.clear();
        }
    }
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "task": "late", "job_id": job }),
    )
    .await
    .expect_err("steer after shutdown must error before the turn settles");
    assert!(err.contains("shutdown"), "{err}");
    let queued = crate::kernel::peer::job::lock_registry()
        .jobs
        .get(&job)
        .map_or(0, |e| e.queue.len());
    assert_eq!(queued, 0);
    release.notify_waiters();
    wait_idle(&job).await;
}
struct SteerHost {
    release: Arc<tokio::sync::Notify>,
    started: Arc<tokio::sync::Notify>,
    steered: std::sync::Mutex<Vec<(String, String)>>,
}

impl OirHost for SteerHost {
    fn run_turn(&self, request: OirTurnRequest, _cancel: CancellationToken) -> OirTurnFuture {
        let release = Arc::clone(&self.release);
        let started = Arc::clone(&self.started);
        Box::pin(async move {
            started.notify_one();
            release.notified().await;
            Ok(completed_outcome(&request, "completed"))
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

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn continued_oir_job_keeps_native_steer() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let db = record_path("hold-db-continue");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let release = Arc::new(tokio::sync::Notify::new());
    let started = Arc::new(tokio::sync::Notify::new());
    let host = Arc::new(SteerHost {
        release: Arc::clone(&release),
        started: Arc::clone(&started),
        steered: std::sync::Mutex::new(Vec::new()),
    });
    let ctx = PeerCtx {
        store,
        parent_sid: parent,
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![oir_template()]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
        oir_host: Some(host.clone()),
    };
    let job = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "first", "peer": "deep" }),
        )
        .await
        .expect("first"),
    );
    started.notified().await;
    release.notify_one();
    wait_idle(&job).await;
    // Continuing the idle job must restore the oir handle so a steer
    // during the next turn injects natively (no fallback).
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "job_id": job, "task": "second" }),
    )
    .await
    .expect("continue");
    assert_eq!(ack_job(&ack), job);
    started.notified().await;
    let steer = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "job_id": job, "task": "narrow" }),
    )
    .await
    .expect("steer");
    assert!(!steer.contains("fallback"), "{steer}");
    assert_eq!(host.steered.lock().unwrap().len(), 1);
    release.notify_waiters();
    wait_idle(&job).await;
}
