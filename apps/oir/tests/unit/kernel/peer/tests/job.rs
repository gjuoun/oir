//! Step 4 job tests: background ack/completion, store records,
use super::super::job::lock_registry;
use super::{
    ack_job, completed_peer, ctx_for, fixture_command, job_gate, parent_session, prompt,
    record_path, store_parent, wait_injected,
};
use crate::kernel::jobs::{JobKind, JobOutcome, JobState, get_for_owner, list_for_owner, remove};
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::template::{PeerKind, PeerLoadError, PeerTemplate};
use crate::kernel::peer::{call_tool, inject_completed_peer, running_count};
use crate::kernel::store::Store;
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;
#[tokio::test(flavor = "current_thread")]
async fn peer_job_validation_errors() {
    let record = record_path("job-validation");
    let (store, parent) = store_parent("job-validation-db").expect("store");
    let mut ctx = ctx_for(store, &parent, &record, 4, &[]);
    ctx.errors = Arc::new(vec![PeerLoadError {
        name: "broken".to_owned(),
        path: record.clone(),
        message: "peer template broken has unknown frontmatter key".to_owned(),
    }]);
    for (name, tool, input, needle) in [
        (
            "broken peer",
            "peer_prompt",
            json!({ "task": "x", "peer": "broken" }),
            "not usable",
        ),
        (
            "missing peer",
            "peer_prompt",
            json!({ "task": "x" }),
            "requires peer",
        ),
        (
            "unknown job",
            "peer_prompt",
            json!({ "task": "x", "job_id": "s_nope0" }),
            "unknown peer job",
        ),
        (
            "blank task",
            "peer_prompt",
            json!({ "task": "   ", "peer": "agy" }),
            "non-empty string task",
        ),
        (
            "task and job_id",
            "peer_prompt",
            json!({ "task": "x", "peer": "agy", "job_id": "s_abc123" }),
            "not both",
        ),
        (
            "empty job_id",
            "peer_prompt",
            json!({ "task": "x", "job_id": "" }),
            "must not be empty",
        ),
        ("kill without id", "peer_kill", json!({}), "requires job_id"),
        (
            "kill unknown",
            "peer_kill",
            json!({ "job_id": "s_nope0" }),
            "unknown peer job",
        ),
        (
            "steer unknown",
            "peer_steer",
            json!({ "task": "x", "job_id": "s_nope0" }),
            "unknown peer job",
        ),
        (
            "steer blank",
            "peer_steer",
            json!({ "task": "  ", "job_id": "s_nope0" }),
            "non-empty string task",
        ),
    ] {
        let __c1 = call_tool(&ctx, tool, &input).await;
        let err = __c1.expect_err("invalid call must error");
        assert!(err.contains(needle), "{name}: {tool}: {err}");
    }
    let _gate = job_gate("jobs-peer");
    let db = record_path("jobs-peer-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let owner = parent_session(&store);
    let job_id = "s_peerjob1";
    let ctx = PeerCtx {
        store: store.clone(),
        parent_sid: owner.clone(),
        cwd: std::env::temp_dir(),
        templates: Arc::new(vec![peer_template()]),
        errors: Arc::new(Vec::new()),
        max_parallel: 4,
    };
    let template = peer_template();
    crate::kernel::peer::job_start::record_started(
        &ctx,
        job_id,
        &template,
        &std::env::temp_dir(),
        "p1",
    )
    .expect("record_started");
    store_mut.flush().expect("flush spawn");
    let jobs = store.jobs_for_root(&owner).expect("jobs");
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].status, "running", "unreported job still running");
    assert_eq!(jobs[0].ended_ns, None);
    assert_eq!(jobs[0].parent_session, owner);
    assert_eq!(jobs[0].session_id.as_deref(), Some(job_id));
    lock_registry()
        .completed
        .push(completed_peer(&owner, job_id, "agy", "p1", "done report"));
    assert!(inject_completed_peer(&store, &owner).expect("inject"));
    store_mut.flush().expect("flush report");
    let jobs = store.jobs_for_root(&owner).expect("jobs");
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(jobs[0].status, "done", "completed must normalize to done");
    assert!(jobs[0].ended_ns.is_some(), "ended_ns set: {jobs:?}");
    assert_eq!(jobs[0].parent_session, owner);
    for suffix in ["", "-wal", "-shm"] {
        let _ = std::fs::remove_file(format!("{}{suffix}", db.display()));
    }
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_prompt_name_persists_and_renders() {
    let _gate = super::job_gate("gate");
    let record = record_path("job-name");
    let (store, parent) = store_parent("job-name-db").expect("store");
    let ctx = ctx_for(store.clone(), &parent, &record, 4, &[]);
    let ack = prompt(
        &ctx,
        json!({"task": "named task", "peer": "agy", "name": "w1-peer"}),
    )
    .await
    .expect("prompt ack");
    let job_id = ack_job(&ack);
    assert!(wait_injected(&store, &parent).await, "completion injected");
    let __c2 = store.get_session(&job_id);
    let session = __c2.expect("job session").expect("row");
    assert_eq!(session.name, "w1-peer");
    let row = crate::kernel::jobs::get(&job_id).expect("jobs row");
    assert_eq!(row.name, "w1-peer");
    let texts = |store: &crate::kernel::store::Store| -> Vec<String> {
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
    let ack = prompt(
        &ctx,
        json!({ "task": "again", "job_id": job_id, "name": "other" }),
    )
    .await
    .expect("continue ack");
    assert!(ack.contains("running"), "{ack}");
    let __a = wait_injected(&store, &parent).await;
    assert!(__a, "second completion injected");
    let results = texts(&store);
    assert_eq!(results.len(), 2, "{results:?}");
    assert!(results[1].contains(r#"name="w1-peer""#), "{}", results[1]);
    remove(&job_id);
    let record = record_path("job-bad-name");
    let (store, parent) = store_parent("job-bad-name-db").expect("store");
    let ctx = ctx_for(store.clone(), &parent, &record, 4, &[]);
    let before = store.head_path(&parent).expect("parent events").len();
    let running_before = running_count();
    let __g0 = prompt(&ctx, json!({ "task": "x", "peer": "agy", "name": "a b" })).await;
    let err = __g0.expect_err("bad name must error");
    assert!(err.contains("name must match"), "{err}");
    assert_eq!(running_count(), running_before, "no slot taken");
    let __a = store.head_path(&parent).expect("parent events").len();
    assert_eq!(__a, before, "no session/events created");
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn queued_visible_during_startup_and_max_tokens_outcome() {
    let _gate = super::job_gate("gate");
    let record = record_path("job-queued-max");
    let (store, parent) = store_parent("job-queued-max-db").expect("store");
    let __a0 = store.clone();
    let __a1 = &parent;
    let ctx = ctx_for(__a0, __a1, &record, 4, &[("FAKE_ACP_STOP", "max_tokens")]);
    let ctx2 = ctx.clone();
    let task = tokio::spawn(async move {
        call_tool(&ctx2, "peer_prompt", &json!({"task":"hi","peer":"agy"})).await
    });
    let mut saw_queued = false;
    for _ in 0..2000 {
        for row in list_for_owner(&parent) {
            if row.kind == JobKind::Peer && row.state == JobState::Queued {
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
    let d = get_for_owner(&parent, &job_id).expect("row after settle");
    let __a = &d.outcome;
    let __b = &Some(JobOutcome::MaxTokens);
    assert_eq!(__a, __b, "max_tokens outcome: {d:?}");
    remove(&job_id);
}
fn peer_template() -> PeerTemplate {
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: fixture_command(),
        model: None,
        effort: None,
        mode: None,
        description: "fake".to_owned(),
        env: BTreeMap::new(),
        prompt: "role".to_owned(),
    }
}
