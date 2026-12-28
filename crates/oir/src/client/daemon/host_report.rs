//! Host-mode report injection (OIR-160): formats peer/subagent
//! report events appended to the host session since the last round
//! into the next session/prompt text.

use serde_json::{Value, json};

use crate::kernel::store::Store;
use crate::kernel::types::kind;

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
