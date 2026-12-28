//! Host-mode report injection (OIR-160): formats peer/subagent
//! report events appended to the host session since the last round
//! into the next session/prompt text.

use serde_json::{Value, json};

use crate::kernel::peer::{PeerTemplate, PeerTurnOutcome};
use crate::kernel::store::{AppendOptions, Store};
use crate::kernel::types::kind;

use super::host_update::HostTurn;

/// Harness session id recorded for a host session (the last
/// `host_session` event), so a later run can resume it via session/load.
pub(crate) fn stored_harness_session(store: &Store, sid: &str) -> Option<String> {
    let events = store.head_path(sid).ok()?;
    let event = events.iter().rev().find(|e| e.kind == kind::HOST_SESSION)?;
    serde_json::from_str::<Value>(&event.payload)
        .ok()?
        .get("harness_session_id")?
        .as_str()
        .map(str::to_owned)
}

/// Records the harness session id of a freshly started host session.
pub(crate) fn record_harness_session(
    store: &mut Store,
    sid: &str,
    template: &str,
    harness_session_id: &str,
) {
    let payload = json!({ "template": template, "harness_session_id": harness_session_id });
    let _ = store.append(
        sid,
        kind::HOST_SESSION,
        &payload.to_string(),
        AppendOptions::default(),
    );
}

/// Appends one host round to the store: the user prompt sent to the
/// harness, the assistant event (text + tool_use blocks, usage, stop
/// reason, model) and one tool_result event per finished tool call.
pub(crate) fn append_round(
    store: &mut Store,
    sid: &str,
    template: &PeerTemplate,
    prompt: &str,
    turn: &HostTurn,
    outcome: &PeerTurnOutcome,
) {
    let user = json!({ "text": prompt }).to_string();
    let _ = store.append(sid, kind::USER, &user, AppendOptions::default());
    let mut content: Vec<Value> = Vec::new();
    if !outcome.report.is_empty() {
        content.push(json!({ "type": "text", "text": outcome.report }));
    }
    content.extend(turn.tool_uses().iter().cloned());
    let usage = turn.usage_line();
    let model = template
        .model
        .clone()
        .unwrap_or_else(|| template.name.clone());
    let assistant = json!({
        "content": content,
        "stop_reason": outcome.stop_reason,
        "model": model,
        "usage": { "input_tokens": usage.input_tokens, "output_tokens": usage.output_tokens },
    });
    let _ = store.append(
        sid,
        kind::ASSISTANT,
        &assistant.to_string(),
        AppendOptions::default(),
    );
    for (id, name, content, is_error) in turn.tool_results() {
        let result = json!({
            "tool_use_id": id,
            "name": name,
            "content": content,
            "is_error": is_error,
        });
        let _ = store.append(
            sid,
            kind::TOOL_RESULT,
            &result.to_string(),
            AppendOptions::default(),
        );
    }
}

/// Number of events on the session head path (baseline for reports).
pub(crate) fn path_len(store: &Store, sid: &str) -> usize {
    store.head_path(sid).map_or(0, |events| events.len())
}

/// Formats the peer/subagent reports appended since the last round into
/// one prompt text (None when there are none).
pub(crate) fn collect_reports(store: &Store, sid: &str, seen: &mut usize) -> Option<String> {
    let events = store.head_path(sid).ok()?;
    let mut texts = Vec::new();
    for event in events.iter().skip(*seen) {
        let parsed = serde_json::from_str::<Value>(&event.payload).ok();
        let text = match (event.kind.as_str(), parsed) {
            (kind::PEER_REPORT, Some(v)) => Some(peer_report_message(&v)),
            (kind::AGENT_REPORT, Some(v)) => Some(agent_report_message(&v)),
            _ => None,
        };
        if let Some(text) = text {
            texts.push(text);
        }
    }
    *seen = events.len();
    (!texts.is_empty()).then(|| texts.join("\n\n"))
}

fn peer_report_message(v: &Value) -> String {
    let job_id = v.get("job_id").and_then(Value::as_str).unwrap_or("");
    let body = json!({
        "status": v.get("status").cloned().unwrap_or(Value::Null),
        "report": v.get("report").cloned().unwrap_or(Value::Null),
        "transcript_path": v.get("transcript_path").cloned().unwrap_or(Value::Null),
        "usage": v.get("usage").cloned().unwrap_or(Value::Null),
    });
    let body = body
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    let job_id = job_id
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('"', "\\u0022");
    format!("<peer-result job-id=\"{job_id}\">\n{body}\n</peer-result>")
}

fn agent_report_message(v: &Value) -> String {
    let preset = v
        .get("preset")
        .or_else(|| v.get("agent"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let status = v.get("status").and_then(Value::as_str).unwrap_or("");
    let job_id = v
        .get("job_id")
        .or_else(|| v.get("agent_id"))
        .or_else(|| v.get("child"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let report = v.get("report").and_then(Value::as_str).unwrap_or("");
    let footer = v.get("footer").and_then(Value::as_str).unwrap_or("");
    let path = v.get("path").and_then(Value::as_str).unwrap_or("");
    let mut text = format!("[subagent job {preset} \u{00b7} {status} \u{00b7} job_id {job_id}]");
    if !path.is_empty() {
        text.push_str(&format!("\nreport: {path}"));
    }
    text.push('\n');
    text.push_str(report);
    if !footer.is_empty() {
        text.push('\n');
        text.push_str(footer);
    }
    text
}

#[cfg(test)]
#[path = "tests/host_report.rs"]
mod tests;
