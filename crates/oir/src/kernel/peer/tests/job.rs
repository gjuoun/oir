//! Step 4 job tests: background ack/completion, store records,
//! peer_report injection with external usage, slot cap, kill-all.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use serde_json::json;

use super::{fixture_command, record_path};
use crate::kernel::peer::inject_completed_peer;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::template::{PeerKind, PeerLoadError, PeerTemplate};
use crate::kernel::store::{SessionOptions, Store};

pub(super) fn job_template(record: &std::path::Path, extra: &[(&str, &str)]) -> PeerTemplate {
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

pub(super) fn ctx_for(store: Store, parent: &str, template: PeerTemplate) -> PeerCtx {
    PeerCtx {
        store,
        parent_sid: parent.to_owned(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![template]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
    }
}

pub(super) async fn wait_injected(store: &Store, parent: &str) -> bool {
    for _ in 0..300 {
        if inject_completed_peer(store, parent).unwrap_or(false) {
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
    assert!(err.contains("not usable"), "{err}");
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
    for (tool, input, needle) in [
        (
            "peer_prompt",
            json!({ "task": "   ", "peer": "agy" }),
            "non-empty string task",
        ),
        (
            "peer_prompt",
            json!({ "task": "x", "peer": "agy", "job_id": "s_abc123" }),
            "not both",
        ),
        (
            "peer_prompt",
            json!({ "task": "x", "job_id": "" }),
            "must not be empty",
        ),
        ("peer_kill", json!({}), "requires job_id"),
        (
            "peer_kill",
            json!({ "job_id": "s_nope0" }),
            "unknown peer job",
        ),
        (
            "peer_steer",
            json!({ "task": "x", "job_id": "s_nope0" }),
            "unknown peer job",
        ),
        (
            "peer_steer",
            json!({ "task": "  ", "job_id": "s_nope0" }),
            "non-empty string task",
        ),
    ] {
        let err = crate::kernel::peer::call_tool(&ctx, tool, &input)
            .await
            .expect_err("invalid call must error");
        assert!(err.contains(needle), "{tool}: {err}");
    }
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_prompt_rejects_bad_name() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-bad-name");
    let db = record_path("job-bad-name-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let ctx = ctx_for(store.clone(), &parent, job_template(&record, &[]));
    let before = store.head_path(&parent).expect("parent events").len();
    let running_before = crate::kernel::peer::running_count();
    let err = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "x", "peer": "agy", "name": "a b" }),
    )
    .await
    .expect_err("bad name must error");
    assert!(err.contains("name must match"), "{err}");
    assert_eq!(
        crate::kernel::peer::running_count(),
        running_before,
        "no slot taken"
    );
    assert_eq!(
        store.head_path(&parent).expect("parent events").len(),
        before,
        "no session/events created"
    );
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_prompt_name_persists_and_renders() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-name");
    let db = record_path("job-name-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let ctx = ctx_for(store.clone(), &parent, job_template(&record, &[]));
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "named task", "peer": "agy", "name": "w1-peer" }),
    )
    .await
    .expect("prompt ack");
    let job_id = serde_json::from_str::<serde_json::Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
    assert!(wait_injected(&store, &parent).await, "completion injected");
    let session = store
        .get_session(&job_id)
        .expect("job session")
        .expect("row");
    assert_eq!(session.name, "w1-peer");
    let row = crate::kernel::jobs::get(&job_id).expect("jobs row");
    assert_eq!(row.name, "w1-peer");
    let texts = |store: &Store| -> Vec<String> {
        store
            .head_path(&parent)
            .expect("parent events")
            .iter()
            .filter(|e| e.kind == "context" && e.payload.contains("<peer-result"))
            .map(|e| {
                serde_json::from_str::<serde_json::Value>(&e.payload).expect("payload")["text"]
                    .as_str()
                    .expect("text")
                    .to_owned()
            })
            .collect()
    };
    let results = texts(&store);
    assert_eq!(results.len(), 1, "{results:?}");
    assert!(results[0].contains(r#"name="w1-peer""#), "{}", results[0]);
    assert!(results[0].contains(r#"outcome="ok""#), "{}", results[0]);
    // Continue with a different name: ignored, stored name kept.
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "again", "job_id": job_id, "name": "other" }),
    )
    .await
    .expect("continue ack");
    assert!(ack.contains("running"), "{ack}");
    assert!(
        wait_injected(&store, &parent).await,
        "second completion injected"
    );
    let results = texts(&store);
    assert_eq!(results.len(), 2, "{results:?}");
    assert!(results[1].contains(r#"name="w1-peer""#), "{}", results[1]);
    crate::kernel::jobs::remove(&job_id);
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn queued_visible_during_startup_and_max_tokens_outcome() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("job-queued-max");
    let db = record_path("job-queued-max-db");
    let store = Store::open(&db).expect("store");
    let parent = store
        .clone()
        .create_session("/tmp", SessionOptions::default())
        .expect("parent");
    let ctx = ctx_for(
        store.clone(),
        &parent,
        job_template(&record, &[("FAKE_ACP_STOP", "max_tokens")]),
    );
    let ctx2 = ctx.clone();
    let task = tokio::spawn(async move {
        crate::kernel::peer::call_tool(&ctx2, "peer_prompt", &json!({"task":"hi","peer":"agy"}))
            .await
    });
    let mut saw_queued = false;
    for _ in 0..2000 {
        for row in crate::kernel::jobs::list_for_owner(&parent) {
            if row.kind == crate::kernel::jobs::JobKind::Peer
                && row.state == crate::kernel::jobs::JobState::Queued
            {
                saw_queued = true;
            }
        }
        if task.is_finished() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
    let ack = task.await.expect("task").expect("peer_prompt ok");
    let v: serde_json::Value = serde_json::from_str(&ack).expect("ack json");
    let job_id = v["job_id"].as_str().expect("job_id").to_owned();
    assert!(saw_queued, "Queued row visible while ACP start pending");
    assert!(wait_injected(&store, &parent).await, "completion injected");
    let d = crate::kernel::jobs::get_for_owner(&parent, &job_id).expect("row after settle");
    assert_eq!(
        d.outcome,
        Some(crate::kernel::jobs::JobOutcome::MaxTokens),
        "max_tokens outcome: {d:?}"
    );
    crate::kernel::jobs::remove(&job_id);
}
