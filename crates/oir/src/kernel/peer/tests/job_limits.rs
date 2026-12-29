//! Parallel-limit and shutdown-generation checks for acp peer jobs
//! (split from steer_race.rs for the 300-line gate).

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::job_tests::job_template;
use super::record_path;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::store::{SessionOptions, Store};

fn ctx_for(
    store: Store,
    parent: &str,
    record: &std::path::Path,
    max_parallel: u32,
    extra: &[(&str, &str)],
) -> PeerCtx {
    PeerCtx {
        store,
        parent_sid: parent.to_owned(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![job_template(record, extra)]),
        errors: Arc::new(Vec::new()),
        max_parallel,
    }
}

fn parent_session(store: &Store) -> String {
    let mut store_mut = store.clone();
    store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent")
}

async fn wait_idle(job_id: &str) {
    for _ in 0..1000 {
        let idle = crate::kernel::peer::job::lock_registry()
            .jobs
            .get(job_id)
            .is_none_or(|e| !e.running);
        if idle {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("job {job_id} did not settle");
}

async fn wait_prompt_count(record: &std::path::Path, n: usize) {
    for _ in 0..1000 {
        let text = std::fs::read_to_string(record).unwrap_or_default();
        if text.lines().filter(|l| l.contains("prompt_texts")).count() >= n {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("fixture never recorded {n} prompt(s)");
}

fn remove_job(job_id: &str) {
    let entry = crate::kernel::peer::job::lock_registry()
        .jobs
        .remove(job_id);
    if let Some(entry) = entry
        && let Some(session) = &entry.session
    {
        session.kill_child();
    }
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
    let record = record_path("job-limit-acp");
    let db = record_path("job-limit-acp-db");
    let store = Store::open(&db).expect("store");
    let parent = parent_session(&store);
    let ctx = ctx_for(store, &parent, &record, 1, &[("FAKE_ACP_DELAY_MS", "4000")]);
    let job_a = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "a", "peer": "agy" }),
        )
        .await
        .expect("job a"),
    );
    wait_prompt_count(&record, 1).await;
    wait_idle(&job_a).await;
    let job_b = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "b", "peer": "agy" }),
        )
        .await
        .expect("job b"),
    );
    wait_prompt_count(&record, 2).await;
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "a2", "job_id": job_a }),
    )
    .await
    .expect_err("continuing an idle job must respect peer_max_parallel");
    assert!(err.contains("peer limit reached"), "{err}");
    let _ = crate::kernel::peer::call_tool(&ctx, "peer_kill", &json!({ "job_id": job_b })).await;
    wait_idle(&job_b).await;
    remove_job(&job_a);
    remove_job(&job_b);
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_steer_rejects_job_stopped_by_shutdown() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-shutdown-acp");
    let db = record_path("job-shutdown-acp-db");
    let store = Store::open(&db).expect("store");
    let parent = parent_session(&store);
    let ctx = ctx_for(
        store,
        &parent,
        &record,
        4,
        &[("FAKE_ACP_MODE", "steer"), ("FAKE_ACP_DELAY_MS", "60000")],
    );
    let job = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "a", "peer": "agy" }),
        )
        .await
        .expect("job"),
    );
    wait_prompt_count(&record, 1).await;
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
    remove_job(&job);
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn continued_acp_job_keeps_native_steer() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-continue-acp");
    let db = record_path("job-continue-acp-db");
    let store = Store::open(&db).expect("store");
    let parent = parent_session(&store);
    let ctx = ctx_for(
        store,
        &parent,
        &record,
        4,
        &[("FAKE_ACP_MODE", "steer"), ("FAKE_ACP_DELAY_MS", "3000")],
    );
    let job = ack_job(
        &crate::kernel::peer::call_tool(
            &ctx,
            "peer_prompt",
            &json!({ "task": "first", "peer": "agy" }),
        )
        .await
        .expect("first"),
    );
    wait_prompt_count(&record, 1).await;
    wait_idle(&job).await;
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "job_id": job, "task": "second" }),
    )
    .await
    .expect("continue");
    assert_eq!(ack_job(&ack), job);
    wait_prompt_count(&record, 2).await;
    let steer = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "job_id": job, "task": "narrow" }),
    )
    .await
    .expect("steer");
    assert!(!steer.contains("fallback"), "{steer}");
    wait_idle(&job).await;
    remove_job(&job);
}
