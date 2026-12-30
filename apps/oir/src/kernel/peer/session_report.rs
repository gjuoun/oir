//! Peer session helpers split from session.rs for the 300-line gate:
//! harness config-option application, transcript appends, report and
//! usage extraction.

use std::io::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use super::acp::AcpConn;
use super::session::PeerTurnOutcome;
use super::template::PeerTemplate;

/// Apply template model/effort/mode per the harness's advertised
/// configOptions: present configIds go through set_config_option;
/// a model without a model configId goes through set_model (agy);
/// absent effort/mode configIds are not invented. Harnesses differ
/// in the option identifier field (`configId`, or kiro v3's `id`) and
/// in the effort option name (`effort`, or kiro's `effortLevel`); both
/// shapes are recognised, and the name that matched is sent back.
pub(super) async fn apply_settings(
    conn: &AcpConn,
    session_id: &str,
    template: &PeerTemplate,
    config_options: &Value,
) -> Result<(), String> {
    // kiro exposes effortLevel only after switching to a model that
    // supports it, returning the new full configOptions from
    // session/set_config_option; keep the live snapshot updated.
    let mut current = config_options.clone();
    for (kind, candidates, value) in [
        ("model", &["model"][..], &template.model),
        ("effort", &["effort", "effortLevel"][..], &template.effort),
        ("mode", &["mode"][..], &template.mode),
    ] {
        let Some(value) = value else { continue };
        if let Some(config_id) = candidates.iter().find(|c| config_present(&current, c)) {
            let response = conn
                .request(
                    "session/set_config_option",
                    json!({ "sessionId": session_id, "configId": config_id, "value": value }),
                )
                .await?;
            if let Some(options) = response.get("configOptions").and_then(Value::as_array) {
                current = Value::Array(options.clone());
            }
        } else if kind == "model" {
            conn.request(
                "session/set_model",
                json!({ "sessionId": session_id, "modelId": value }),
            )
            .await?;
        }
    }
    Ok(())
}

/// True when `options` advertises `config_id`; kiro v3 uses `id` and
/// some frames set `configId: null`, so fall back to `id` unless
/// `configId` is a string.
pub(super) fn config_present(options: &Value, config_id: &str) -> bool {
    options.as_array().is_some_and(|opts| {
        opts.iter().any(|o| {
            o.get("configId")
                .and_then(Value::as_str)
                .or_else(|| o.get("id").and_then(Value::as_str))
                == Some(config_id)
        })
    })
}

pub(super) fn append_transcript(path: &Path, updates: &[Value]) {
    if updates.is_empty() {
        return;
    }
    let Some(mut file) = super::job::open_private_append(path) else {
        return;
    };
    for update in updates {
        if let Ok(line) = serde_json::to_string(update) {
            let _ = writeln!(file, "{line}");
        }
    }
}

pub(super) fn extract_report(updates: &[Value]) -> String {
    let mut report = String::new();
    for frame in updates {
        let update = &frame["params"]["update"];
        if update.get("sessionUpdate").and_then(Value::as_str) == Some("agent_message_chunk")
            && let Some(text) = update["content"]["text"].as_str()
        {
            report.push_str(text);
        }
    }
    report
}

struct ToolAcc {
    id: String,
    title: String,
    status: String,
    raw_input: Option<Value>,
    output: String,
}

impl ToolAcc {
    fn empty(id: String) -> ToolAcc {
        ToolAcc {
            id,
            title: String::new(),
            status: String::new(),
            raw_input: None,
            output: String::new(),
        }
    }
}

fn tool_texts(value: &Value, out: &mut String) {
    match value {
        Value::String(s) => out.push_str(s),
        Value::Array(items) => {
            for item in items {
                tool_texts(item, out);
            }
        }
        Value::Object(_) => {
            if let Some(text) = value.get("text").and_then(Value::as_str) {
                out.push_str(text);
            } else if let Some(content) = value.get("content") {
                tool_texts(content, out);
            }
        }
        _ => {}
    }
}

fn flush_peer_message(
    out: &mut Vec<(&'static str, String)>,
    text: &mut String,
    thought: &mut String,
) {
    // Clean before judging emptiness: a chunk of pure control chars
    // must not land an empty peer_message event.
    let clean_text = super::transcript::clean_controls(text);
    let clean_thought = super::transcript::clean_controls(thought);
    text.clear();
    thought.clear();
    if clean_text.is_empty() && clean_thought.is_empty() {
        return;
    }
    let mut payload = json!({ "text": clean_text });
    if !clean_thought.is_empty() {
        payload["thought"] = json!(clean_thought);
    }
    out.push((
        crate::kernel::types::kind::PEER_MESSAGE,
        payload.to_string(),
    ));
}

fn flush_peer_tool(out: &mut Vec<(&'static str, String)>, tool: ToolAcc) {
    let mut payload = json!({
        "title": super::transcript::clean_controls(&tool.title),
        "status": super::transcript::clean_controls(&tool.status),
        "output": super::transcript::clean_controls(&tool.output),
    });
    if !tool.id.is_empty() {
        payload["tool_call_id"] = json!(tool.id);
    }
    if let Some(raw) = tool.raw_input {
        payload["raw_input"] = raw;
    }
    out.push((crate::kernel::types::kind::PEER_TOOL, payload.to_string()));
}

/// Fold one prompt round of ACP updates into peer_message/peer_tool
/// event records: consecutive message/thought chunks merge into one
/// message segment (flushed at a tool_call or round end); tool_call /
/// tool_call_update fold by toolCallId into one tool record (flushed
/// at a terminal status or round end). Other update kinds are ignored
/// and missing fields degrade to empty, never panic.
pub(super) fn peer_event_records(updates: &[Value]) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
    let mut text = String::new();
    let mut thought = String::new();
    let mut tools: Vec<ToolAcc> = Vec::new();
    for frame in updates {
        let update = &frame["params"]["update"];
        let kind = update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("");
        let chunk = update["content"]["text"].as_str().unwrap_or("");
        match kind {
            "agent_message_chunk" => text.push_str(chunk),
            "agent_thought_chunk" => thought.push_str(chunk),
            "tool_call" | "tool_call_update" => {
                if kind == "tool_call" {
                    flush_peer_message(&mut out, &mut text, &mut thought);
                }
                let id = update
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                // An id-less tool_call is its own invocation (never fold
                // two distinct calls together); an id-less update folds
                // into the most recent id-less tool.
                let pos = if kind == "tool_call" && id.is_empty() {
                    tools.push(ToolAcc::empty(id.clone()));
                    tools.len() - 1
                } else {
                    let found = if id.is_empty() {
                        tools.iter().rposition(|t| t.id.is_empty())
                    } else {
                        tools.iter().position(|t| t.id == id)
                    };
                    found.unwrap_or_else(|| {
                        tools.push(ToolAcc::empty(id.clone()));
                        tools.len() - 1
                    })
                };
                let tool = &mut tools[pos];
                if tool.title.is_empty() {
                    tool.title = update
                        .get("title")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                }
                if let Some(status) = update
                    .get("status")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    tool.status = status.to_owned();
                }
                if tool.raw_input.is_none() {
                    tool.raw_input = update.get("rawInput").cloned().filter(|v| !v.is_null());
                }
                if let Some(content) = update.get("content") {
                    tool_texts(content, &mut tool.output);
                }
                if matches!(tool.status.as_str(), "completed" | "failed" | "cancelled") {
                    flush_peer_tool(&mut out, tools.remove(pos));
                }
            }
            _ => {}
        }
    }
    flush_peer_message(&mut out, &mut text, &mut thought);
    for tool in tools {
        flush_peer_tool(&mut out, tool);
    }
    out
}

fn usage_field(usage: &Value, keys: &[&str]) -> i64 {
    keys.iter()
        .find_map(|k| usage.get(k).and_then(Value::as_i64))
        .map_or(0, |v| v.max(0))
}

/// Normalize server usage (result.usage, else the last usage_update)
/// into the external ledger shape carried in peer payloads.
pub(super) fn normalize_usage(result: &Value, updates: &[Value]) -> Value {
    let from_update = updates.iter().rev().find_map(|frame| {
        let update = &frame["params"]["update"];
        (update.get("sessionUpdate").and_then(Value::as_str) == Some("usage_update"))
            .then(|| update.get("usage").cloned())
            .flatten()
    });
    let raw = result
        .get("usage")
        .cloned()
        .or(from_update)
        .unwrap_or_else(|| json!({}));
    json!({
        "input_tokens": usage_field(&raw, &["inputTokens", "input_tokens", "promptTokens", "prompt_tokens"]),
        "output_tokens": usage_field(&raw, &["outputTokens", "output_tokens", "completionTokens", "completion_tokens"]),
        "cache_read_tokens": usage_field(&raw, &["cacheReadTokens", "cache_read_tokens", "cacheReadInputTokens"]),
        "cache_write_tokens": usage_field(&raw, &["cacheWriteTokens", "cache_write_tokens", "cacheCreationInputTokens"]),
        "external": true,
        "raw": raw,
    })
}

/// Settled outcome for a turn cancelled before or during the round.
pub(super) fn cancelled_outcome(path: &Path, updates: Vec<Value>) -> PeerTurnOutcome {
    PeerTurnOutcome {
        status: "cancelled".to_owned(),
        report: String::new(),
        usage: normalize_usage(&json!({}), &[]),
        stop_reason: "cancelled".to_owned(),
        transcript_path: path.to_path_buf(),
        updates,
    }
}
