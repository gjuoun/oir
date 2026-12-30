//! Job-level peer events 落库 (OIR-182 Step 2): after one tool_calls
//! round the peer session head is spawn/message/tool/message/turn.

use std::time::Duration;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::job_tests::{ctx_for, job_template, wait_injected};
// session-level cancelled case uses the fake ACP fixture directly.
use super::record_path;
use crate::kernel::peer::transcript_path_for;
use crate::kernel::store::{SessionOptions, Store};

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_events_job_kind_sequence_and_payloads() {
    let _gate = super::job_gate("gate");
    let record = record_path("events-job");
    let db = record_path("events-job-db");
    let store = Store::open(&db).expect("store");
    let mut store_mut = store.clone();
    let parent = store_mut
        .create_session("/tmp", SessionOptions::default())
        .expect("parent session");
    let ctx = ctx_for(
        store.clone(),
        &parent,
        job_template(&record, &[("FAKE_ACP_MODE", "tool_calls")]),
    );
    let ack = crate::kernel::peer::call_tool(
        &ctx,
        "peer_prompt",
        &json!({ "task": "first task", "peer": "agy" }),
    )
    .await
    .expect("prompt ack");
    let job_id = serde_json::from_str::<Value>(&ack).expect("ack json")["job_id"]
        .as_str()
        .expect("job_id")
        .to_owned();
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
    assert!(
        events[1].tainted && events[2].tainted,
        "peer events tainted"
    );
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
}

fn session_template(record: &std::path::Path) -> crate::kernel::peer::template::PeerTemplate {
    use crate::kernel::peer::template::{PeerKind, PeerTemplate};
    use std::collections::BTreeMap;
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    env.insert(
        "FAKE_ACP_RECORD".to_owned(),
        record.to_string_lossy().into_owned(),
    );
    env.insert("FAKE_ACP_MODE".to_owned(), "tool_calls".to_owned());
    env.insert("FAKE_ACP_DELAY_MS".to_owned(), "60000".to_owned());
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: super::fixture_command(),
        model: None,
        effort: None,
        mode: None,
        description: "fake agy".to_owned(),
        env,
        prompt: "role prompt".to_owned(),
    }
}

/// Cancel as soon as the target chunk streams in (no polling, no
/// spin): the harness honours session/cancel and answers cancelled.
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_events_job_cancelled_outcome_carries_updates() {
    let _gate = super::job_gate("gate");
    let record = record_path("events-job-cancel");
    let path = super::transcript_path("events-job-cancel-t");
    let mut session = crate::kernel::peer::PeerSession::start(
        session_template(&record),
        &std::env::temp_dir(),
        path.clone(),
    )
    .await
    .expect("start");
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

/// Harness ignores session/cancel: the round settles in the
/// `round.cancelled` branch after the grace window, which appends the
/// transcript and returns the collected updates.
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_events_job_ignored_cancel_hits_cancelled_round_branch() {
    let _gate = super::job_gate("gate");
    let record = record_path("events-job-ignore-cancel");
    let path = super::transcript_path("events-job-ignore-cancel-t");
    let mut template = session_template(&record);
    template
        .env
        .insert("FAKE_ACP_MODE".to_owned(), "ignore_cancel".to_owned());
    let mut session =
        crate::kernel::peer::PeerSession::start(template, &std::env::temp_dir(), path.clone())
            .await
            .expect("start");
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
