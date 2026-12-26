//! Event path -> model messages (owner: OIR-16 / M1-T5, wave 2).
//!
//! Rebuilds the Anthropic-shaped message list from a store head path
//! and defines the event payload shapes the Turn writes. Mirrors the
//! oi MsgBuilder semantics at M1 scale (oi src/agent.zig): user events
//! carry {"text"}, assistant events carry {"content":[blocks]}
//! verbatim, tool_result events carry {"tool_use_id","content",
//! "is_error"} and become user tool_result blocks; orphaned results
//! are dropped and unanswered tool_use ids are flushed as synthetic
//! error results so the alternation the providers require holds.

use serde_json::{Value, json};

use crate::kernel::llm::{StreamResult, ToolDef};
use crate::kernel::store::Event;
use crate::kernel::types::kind;

/// Minimal static M1 system prompt. Wording is intentionally short:
/// identity, working-directory discipline, and tool preference.
pub fn system_prompt() -> String {
    "You are oir, an agent running in the user's workspace. Answer the user's request directly. Use the available tools to inspect files before claiming their contents, and to make changes the user asked for. Paths given to tools are relative to the workspace unless absolute. When a tool result answers the request, reply with the final answer and no further tool calls."
    .to_owned()
}

/// Map the built-in tool registry to model-facing tool definitions.
/// Order is the specs() order and must not change mid-session.
pub fn tool_defs() -> Vec<ToolDef> {
    crate::tools::specs()
        .into_iter()
        .map(|s| ToolDef::new(s.name, s.description, s.schema))
        .collect()
}

/// Payload for a user event: {"text": ...}.
pub fn user_payload(text: &str) -> String {
    json!({ "text": text }).to_string()
}

/// Payload for an assistant event built from a finished stream:
/// content blocks (thinking, text, tool_use in index order) plus
/// stop_reason/model/message_id when present and a usage object.
pub fn assistant_payload(result: &StreamResult) -> String {
    let mut content: Vec<Value> = Vec::new();
    if !result.thinking.is_empty() {
        content.push(json!({ "type": "thinking", "thinking": result.thinking }));
    }
    if !result.text.is_empty() {
        content.push(json!({ "type": "text", "text": result.text }));
    }
    let mut calls: Vec<_> = result.tool_calls.iter().collect();
    calls.sort_by_key(|c| c.index);
    for call in calls {
        let input = call
            .args()
            .filter(serde_json::Value::is_object)
            .unwrap_or_else(|| json!({}));
        content.push(json!({
            "type": "tool_use",
            "id": call.id,
            "name": call.name,
            "input": input,
        }));
    }
    let mut obj = serde_json::Map::new();
    obj.insert("content".to_owned(), Value::Array(content));
    if let Some(sr) = &result.stop_reason {
        obj.insert("stop_reason".to_owned(), json!(sr));
    }
    if let Some(m) = &result.model {
        obj.insert("model".to_owned(), json!(m));
    }
    if let Some(id) = &result.message_id {
        obj.insert("message_id".to_owned(), json!(id));
    }
    if let Some(ttft) = result.ttft_ms {
        obj.insert("ttft_ms".to_owned(), json!(ttft));
    }
    if let Some(decode) = result.decode_ms {
        obj.insert("decode_ms".to_owned(), json!(decode));
    }
    obj.insert(
        "usage".to_owned(),
        json!({
            "input_tokens": result.usage.input_tokens,
            "output_tokens": result.usage.output_tokens,
        }),
    );
    Value::Object(obj).to_string()
}

fn parse(payload: &str) -> Option<Value> {
    serde_json::from_str(payload).ok()
}

fn push_msg(msgs: &mut Vec<Value>, role: &str, mut blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = msgs.last_mut()
        && last.get("role").and_then(Value::as_str) == Some(role)
        && let Some(existing) = last.get_mut("content").and_then(Value::as_array_mut)
    {
        existing.append(&mut blocks);
        return;
    }
    msgs.push(json!({ "role": role, "content": blocks }));
}

fn tool_result_block(id: &str, content: &str, is_error: bool, images: &[Value]) -> Value {
    let mut blk = json!({
        "type": "tool_result",
        "tool_use_id": id,
        "content": content,
    });
    if !images.is_empty() {
        blk["images"] = json!(images);
    }
    if is_error {
        blk["is_error"] = json!(true);
    }
    blk
}

fn user_blocks(v: &Value) -> Vec<Value> {
    let mut blocks = Vec::new();
    if let Some(text) = v.get("text").and_then(Value::as_str)
        && !text.is_empty()
    {
        blocks.push(json!({ "type": "text", "text": text }));
    }
    if let Some(extra) = v.get("blocks").and_then(Value::as_array) {
        blocks.extend(extra.iter().cloned());
    }
    blocks
}

/// Rebuild Anthropic-shaped messages from a root-to-leaf event path.
pub fn build_messages(events: &[Event]) -> Value {
    let mut msgs: Vec<Value> = Vec::new();
    let mut pending: Vec<String> = Vec::new();
    for ev in events {
        match ev.kind.as_str() {
            kind::USER | kind::STEER | kind::CONTEXT => {
                let Some(v) = parse(&ev.payload) else {
                    continue;
                };
                push_msg(&mut msgs, "user", user_blocks(&v));
            }
            kind::ASSISTANT => {
                let Some(v) = parse(&ev.payload) else {
                    continue;
                };
                if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                    continue;
                }
                let Some(content) = v.get("content").and_then(Value::as_array) else {
                    continue;
                };
                if content.is_empty() {
                    continue;
                }
                for blk in content {
                    if blk.get("type").and_then(Value::as_str) == Some("tool_use")
                        && let Some(id) = blk.get("id").and_then(Value::as_str)
                    {
                        pending.push(id.to_owned());
                    }
                }
                push_msg(&mut msgs, "assistant", content.clone());
            }
            "agent_report" => {
                let Some(v) = parse(&ev.payload) else {
                    continue;
                };
                let agent_name = v.get("agent").and_then(Value::as_str).unwrap_or("");
                let status = v.get("status").and_then(Value::as_str).unwrap_or("");
                let agent_id = v.get("agent_id").and_then(Value::as_str).unwrap_or("");
                let report = v.get("report").and_then(Value::as_str).unwrap_or("");
                let footer = v.get("footer").and_then(Value::as_str).unwrap_or("");
                let path = v.get("path").and_then(Value::as_str).unwrap_or("");
                let mut text =
                    format!("[agent {agent_name} \u{00b7} {status} \u{00b7} id {agent_id}]");
                if !path.is_empty() {
                    text.push_str(&format!("\nreport: {path}"));
                }
                text.push('\n');
                text.push_str(report);
                if !footer.is_empty() {
                    text.push('\n');
                    text.push_str(footer);
                }
                push_msg(
                    &mut msgs,
                    "user",
                    vec![json!({ "type": "text", "text": text })],
                );
            }
            kind::TOOL_RESULT => {
                let Some(v) = parse(&ev.payload) else {
                    continue;
                };
                let Some(id) = v.get("tool_use_id").and_then(Value::as_str) else {
                    continue;
                };
                let Some(pos) = pending.iter().position(|p| p == id) else {
                    continue; // orphaned result (rewound past its tool_use)
                };
                pending.remove(pos);
                let content = v.get("content").and_then(Value::as_str).unwrap_or("");
                let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                let images = v
                    .get("images")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                push_msg(
                    &mut msgs,
                    "user",
                    vec![tool_result_block(id, content, is_error, &images)],
                );
            }
            _ => {}
        }
    }
    if !pending.is_empty() {
        let blocks: Vec<Value> = pending
            .iter()
            .map(|id| {
                tool_result_block(
                    id,
                    "no result was recorded for this call (interrupted)",
                    true,
                    &[],
                )
            })
            .collect();
        push_msg(&mut msgs, "user", blocks);
    }
    Value::Array(msgs)
}

#[cfg(test)]
mod tests;
