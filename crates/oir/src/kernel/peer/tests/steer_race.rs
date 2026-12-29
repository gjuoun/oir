//! Peer steer-after-shutdown race for acp peers.

use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::job_tests::job_template;
use super::record_path;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::store::{SessionOptions, Store};

fn ctx_for(store: Store, parent: &str, record: &std::path::Path) -> PeerCtx {
    let template = job_template(
        record,
        &[("FAKE_ACP_MODE", "steer"), ("FAKE_ACP_DELAY_MS", "60000")],
    );
    PeerCtx {
        store,
        parent_sid: parent.to_owned(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![template]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
    }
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

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_steer_acp_rejects_after_shutdown() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("steer-race-acp");
    let db = record_path("steer-race-acp-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let ctx = ctx_for(store, &parent, &record);
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "first", "peer": "agy" }),
    )
    .await
    .expect("ack");
    let job_id = serde_json::from_str::<serde_json::Value>(&ack).expect("json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    wait_prompt_count(&record, 1).await;
    {
        let mut reg = crate::kernel::peer::job::lock_registry();
        reg.generation += 1;
        if let Some(entry) = reg.jobs.get_mut(&job_id) {
            entry.cancel = None;
            entry.steer = None;
            entry.queue.clear();
        }
    }
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_steer",
        &json!({ "task": "late", "job_id": job_id }),
    )
    .await
    .expect_err("steer after shutdown must error, not queue");
    assert!(err.contains("shutdown"), "{err}");
    let queued = crate::kernel::peer::job::lock_registry()
        .jobs
        .get(&job_id)
        .map_or(0, |e| e.queue.len());
    assert_eq!(queued, 0, "steer must not be queued on a stale job");
    remove_job(&job_id);
}
