//! JSON shapes for the loopback HTTP API: session summaries, store
//! events, jobs, and the AG-UI-style SSE event mapping.

use serde_json::{Value, json};

use crate::kernel::store::{Event, JobInfo, JobTreeNode, SessionSummary};

/// Parses an event payload when it is JSON, else keeps the raw string.
pub(crate) fn payload_value(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
}

fn payload_text(payload: &Value, raw: &str) -> String {
    for key in ["content", "text"] {
        if let Some(s) = payload.get(key).and_then(Value::as_str) {
            return s.to_owned();
        }
    }
    raw.to_owned()
}

fn payload_field<'a>(payload: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| payload.get(*k).and_then(Value::as_str))
}

/// Session summary row (history.rs shape, snake_case JSON).
pub(crate) fn summary_json(s: &SessionSummary) -> Value {
    json!({
        "id": s.id, "created_ns": s.created_ns, "updated_ns": s.updated_ns,
        "head": s.head, "head_seq": s.head_seq, "cwd": s.cwd, "title": s.title,
        "n_events": s.n_events, "parent_session": s.parent_session,
        "root_session": s.root_session, "spawn_event": s.spawn_event,
        "agent": s.agent, "name": s.name, "model": s.model, "effort": s.effort,
        "tokens_in_total": s.tokens_in_total, "tokens_out_total": s.tokens_out_total,
        "cost_micro_total": s.cost_micro_total,
    })
}

/// One store event as REST JSON (payload parsed when JSON).
pub(crate) fn event_json(e: &Event) -> Value {
    json!({
        "id": e.id, "parent_id": e.parent_id, "session_id": e.session_id,
        "seq": e.seq, "depth": e.depth, "ts_ns": e.ts_ns, "kind": e.kind,
        "job_status": e.job_status, "job_ref": e.job_ref,
        "tokens_in": e.tokens_in, "tokens_out": e.tokens_out,
        "cost_micro": e.cost_micro, "tainted": e.tainted,
        "payload": payload_value(&e.payload),
    })
}

/// One jobs-projection row as JSON.
pub(crate) fn job_json(j: &JobInfo) -> Value {
    json!({
        "spawn_event_id": j.spawn_event_id, "session_id": j.session_id,
        "parent_session": j.parent_session, "root_session": j.root_session,
        "kind": j.kind, "agent": j.agent, "name": j.name, "status": j.status,
        "created_ns": j.created_ns, "updated_ns": j.updated_ns,
        "ended_ns": j.ended_ns, "n_events": j.n_events,
    })
}

/// Recursive job-tree node: `{job, session, children}`.
pub(crate) fn tree_node_json(n: &JobTreeNode) -> Value {
    json!({
        "job": job_json(&n.job),
        "session": n.session.as_ref().map(summary_json),
        "children": n.children.iter().map(tree_node_json).collect::<Vec<_>>(),
    })
}

/// Maps one store event to an AG-UI-style JSON event. Common fields on
/// every event: `type`, global `id`, `session_id`/`threadId`, per-session
/// `seq`, `ts_ns`, original store `kind`, parsed `payload`, and token /
/// cost / job bookkeeping. Kind-specific AG-UI fields (`contentDelta`,
/// `toolCallId`, ...) are added for text/tool kinds; everything else
/// becomes `CUSTOM` with `name` = store kind and `value` = payload.
pub(crate) fn agui_event(e: &Event) -> Value {
    let payload = payload_value(&e.payload);
    let text = payload_text(&payload, &e.payload);
    let mut out = json!({
        "id": e.id, "event_id": e.id, "session_id": e.session_id,
        "threadId": e.session_id, "seq": e.seq, "ts_ns": e.ts_ns,
        "kind": e.kind, "parent_id": e.parent_id, "depth": e.depth,
        "job_status": e.job_status, "job_ref": e.job_ref,
        "tokens_in": e.tokens_in, "tokens_out": e.tokens_out,
        "cost_micro": e.cost_micro, "tainted": e.tainted,
        "payload": payload,
    });
    let Some(obj) = out.as_object_mut() else {
        return out;
    };
    let message_id = format!("{}:{}", e.session_id, e.seq);
    let tool_call_id = payload_field(&payload, &["tool_call_id", "toolCallId", "id"])
        .map_or_else(|| message_id.clone(), str::to_owned);
    match e.kind.as_str() {
        "user" | "assistant" => {
            obj.insert("type".into(), json!("TEXT_MESSAGE_CONTENT"));
            obj.insert("role".into(), json!(e.kind));
            obj.insert("messageId".into(), json!(message_id));
            obj.insert("contentDelta".into(), json!(text));
        }
        "tool_use" | "tool_call" => {
            obj.insert("type".into(), json!("TOOL_CALL_START"));
            obj.insert("toolCallId".into(), json!(tool_call_id));
            obj.insert(
                "toolCallName".into(),
                json!(payload_field(&payload, &["name", "tool_name", "tool"]).unwrap_or("tool")),
            );
            obj.insert("messageId".into(), json!(message_id));
        }
        "tool_call_update" | "tool_call_args" => {
            obj.insert("type".into(), json!("TOOL_CALL_ARGS"));
            obj.insert("toolCallId".into(), json!(tool_call_id));
            obj.insert("delta".into(), json!(text));
        }
        "tool_result" => {
            obj.insert("type".into(), json!("TOOL_CALL_RESULT"));
            obj.insert("toolCallId".into(), json!(tool_call_id));
            obj.insert("role".into(), json!("tool"));
            obj.insert("content".into(), json!(text));
        }
        "turn_start" | "run_started" => {
            obj.insert("type".into(), json!("RUN_STARTED"));
            obj.insert("runId".into(), json!(message_id));
        }
        "turn_end" | "run_finished" => {
            obj.insert("type".into(), json!("RUN_FINISHED"));
            obj.insert("runId".into(), json!(message_id));
        }
        other => {
            obj.insert("type".into(), json!("CUSTOM"));
            obj.insert("name".into(), json!(other));
            let value = payload.clone();
            obj.insert("value".into(), value);
        }
    }
    out
}
