//! Parallel-limit and shutdown-generation checks for acp peer jobs
use super::{
    ack_job, ctx_for, ctx_mode_delay, mode_template, prompt, prompt_ok, record_path, remove_job,
    store_parent, wait_idle, wait_injected, wait_prompt_count,
};
use crate::kernel::peer::job::lock_registry;
use crate::kernel::peer::{call_tool, transcript_path_for};
use crate::kernel::store::Store;
use serde_json::{Value, json};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn continue_job_respects_parallel_limit() {
    let _gate = super::job_gate("gate");
    let record = record_path("job-limit-acp");
    let store = Store::open(record_path("job-limit-acp-db")).expect("store");
    let parent = super::parent_session(&store);
    let ctx = ctx_for(store, &parent, &record, 1, &[("FAKE_ACP_DELAY_MS", "4000")]);
    let job_a = ack_job(&prompt_ok(&ctx, "a").await);
    wait_prompt_count(&record, 1).await;
    wait_idle(&job_a).await;
    let job_b = ack_job(&prompt_ok(&ctx, "b").await);
    wait_prompt_count(&record, 2).await;
    let __g0 = prompt(&ctx, json!({ "task": "a2", "job_id": job_a })).await;
    let err = __g0.expect_err("continuing an idle job must respect peer_max_parallel");
    assert!(err.contains("peer limit reached"), "{err}");
    let _ = call_tool(&ctx, "peer_kill", &json!({ "job_id": job_b })).await;
    wait_idle(&job_b).await;
    remove_job(&job_a);
    remove_job(&job_b);
    let record = record_path("job-continue-acp");
    let (store, parent) = super::store_parent("job-continue-acp-db").expect("store");
    let ctx = ctx_mode_delay(store, &parent, &record, "steer", "3000");
    let job = ack_job(&prompt_ok(&ctx, "first").await);
    wait_prompt_count(&record, 1).await;
    wait_idle(&job).await;
    let ack = prompt(&ctx, json!({"job_id": job, "task": "second"}))
        .await
        .expect("continue");
    assert_eq!(ack_job(&ack), job);
    wait_prompt_count(&record, 2).await;
    let steer = call_tool(
        &ctx,
        "peer_steer",
        &json!({"job_id": job, "task": "narrow"}),
    )
    .await
    .expect("steer");
    assert!(!steer.contains("fallback"), "{steer}");
    wait_idle(&job).await;
    remove_job(&job);
    let record = record_path("steer-race-acp");
    let (store, parent) = super::store_parent("steer-race-acp-db").expect("store");
    let ctx = ctx_mode_delay(store, &parent, &record, "steer", "60000");
    let ack = prompt_ok(&ctx, "first").await;
    let job_id = super::ack_job(&ack);
    wait_prompt_count(&record, 1).await;
    {
        let mut reg = lock_registry();
        reg.generation += 1;
        if let Some(entry) = reg.jobs.get_mut(&job_id) {
            entry.cancel = None;
            entry.steer = None;
            entry.queue.clear();
        }
    }
    let err = call_tool(
        &ctx,
        "peer_steer",
        &json!({"task": "late", "job_id": job_id}),
    )
    .await
    .expect_err("steer after shutdown must error, not queue");
    assert!(err.contains("shutdown"), "{err}");
    let queued = lock_registry()
        .jobs
        .get(&job_id)
        .map_or(0, |e| e.queue.len());
    assert_eq!(queued, 0, "steer must not be queued on a stale job");
    remove_job(&job_id);
    let record = record_path("events-job");
    let (store, parent) = store_parent("events-job-db").expect("store");
    let __a0 = store.clone();
    let __a1 = &parent;
    let ctx = ctx_for(__a0, __a1, &record, 4, &[("FAKE_ACP_MODE", "tool_calls")]);
    let ack = prompt_ok(&ctx, "first task").await;
    let job_id = ack_job(&ack);
    assert!(wait_injected(&store, &parent).await, "completion injected");
    let events = store.head_path(&job_id).expect("job events");
    let kinds: Vec<&str> = events.iter().map(|e| e.kind.as_str()).collect();
    assert_eq!(
        kinds,
        vec![
            "peer_spawn",
            "peer_message",
            "peer_tool",
            "peer_message",
            "peer_turn"
        ],
        "{kinds:?}"
    );
    let payload =
        |i: usize| -> Value { serde_json::from_str(&events[i].payload).expect("payload") };
    assert!(
        payload(1)["text"]
            .as_str()
            .expect("text")
            .contains("FAKE-REPORT:"),
        "{}",
        payload(1)
    );
    assert_eq!(payload(1)["thought"], "FAKE-THOUGHT:");
    assert_eq!(payload(2)["title"], "call_mcp_tool");
    assert_eq!(payload(2)["status"], "completed");
    assert_eq!(payload(2)["output"], "ACK-1");
    let __a = events[1].tainted && events[2].tainted;
    assert!(__a, "peer events tainted");
    // Parent peer-result context injection unchanged.
    let parent_events = store.head_path(&parent).expect("parent events");
    let report_ev = parent_events
        .iter()
        .find(|e| e.kind == "context" && e.payload.contains("<peer-result"))
        .expect("peer-result context event");
    let report: Value = serde_json::from_str(&report_ev.payload).expect("payload");
    assert_eq!(report["job_id"], job_id);
    assert_eq!(report["outcome"], "ok");
    // Transcript still holds the raw frames.
    let transcript = std::fs::read_to_string(transcript_path_for(&job_id)).expect("transcript");
    assert!(transcript.contains("agent_message_chunk"), "{transcript}");
    assert!(transcript.contains("agent_thought_chunk"), "{transcript}");
    assert!(transcript.contains("tool_call"), "{transcript}");
    let record = record_path("events-job-ignore-cancel");
    let path = super::transcript_path("events-job-ignore-cancel-t");
    let template = mode_template(&record, "ignore_cancel", &[("FAKE_ACP_DELAY_MS", "60000")]);
    let __c1 = super::start_peer_path(template, path.clone()).await;
    let mut session = __c1.expect("start");
    super::super::session::set_cancel_grace_ms(120);
    let cancel = CancellationToken::new();
    let cancel_on_chunk = cancel.clone();
    let out = tokio::time::timeout(
        Duration::from_secs(10),
        session.prompt_task_stream("work", &cancel, &mut |update: &Value| {
            if update
                .pointer("/params/update/content/text")
                .and_then(Value::as_str)
                == Some("FAKE-REPORT:")
            {
                cancel_on_chunk.cancel();
            }
        }),
    )
    .await
    .expect("cancel grace must settle")
    .expect("prompt_task_stream");
    super::super::session::set_cancel_grace_ms(10_000);
    assert_eq!(out.status, "cancelled", "{out:?}");
    assert_eq!(out.stop_reason, "cancelled");
    assert!(!out.updates.is_empty(), "cancelled round carries updates");
    let transcript = std::fs::read_to_string(&path).expect("transcript written");
    assert!(transcript.contains("FAKE-REPORT:"), "{transcript}");
}
/// Cancel as soon as the target chunk streams in (no polling, no
/// spin): the harness honours session/cancel and answers cancelled.
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_events_job_cancelled_outcome_carries_updates() {
    let _gate = super::job_gate("gate");
    let record = record_path("events-job-cancel");
    let path = super::transcript_path("events-job-cancel-t");
    let template = mode_template(&record, "tool_calls", &[("FAKE_ACP_DELAY_MS", "60000")]);
    let __c2 = super::start_peer_path(template, path.clone()).await;
    let mut session = __c2.expect("start");
    let cancel = CancellationToken::new();
    let cancel_on_chunk = cancel.clone();
    let out = tokio::time::timeout(
        Duration::from_secs(10),
        session.prompt_task_stream("work", &cancel, &mut |update: &Value| {
            if update
                .pointer("/params/update/content/text")
                .and_then(Value::as_str)
                == Some("FAKE-THOUGHT:")
            {
                cancel_on_chunk.cancel();
            }
        }),
    )
    .await
    .expect("cancelled prompt must settle")
    .expect("prompt_task_stream");
    assert_eq!(out.status, "cancelled", "{out:?}");
    assert_eq!(out.stop_reason, "cancelled");
    assert!(!out.updates.is_empty(), "cancelled outcome carries updates");
    let dump = serde_json::to_string(&out.updates).expect("updates json");
    assert!(dump.contains("agent_thought_chunk"), "{dump}");
    let transcript = std::fs::read_to_string(&path).expect("transcript written");
    assert!(transcript.contains("agent_thought_chunk"), "{transcript}");
}
