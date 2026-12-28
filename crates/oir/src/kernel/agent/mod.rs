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
#[cfg(test)]
use crate::kernel::store::Event;
#[cfg(test)]
use crate::kernel::types::kind;

/// Minimal static M1 system prompt. Wording is intentionally short:
/// identity, working-directory discipline, tool preference, and reply style.
pub fn system_prompt() -> String {
    "You are oir, an agent running in the user's workspace. Inspect files with the tools before claiming their contents, and make the requested changes. Paths given to tools are relative to the workspace unless absolute. When a tool result answers the request, reply with the final answer and no further tool calls. Reply concisely, naming every file path you read or change."
    .to_owned()
}

/// Host-mode preamble: the same identity, but the agent is executed by
/// an external harness inside the oir process and file/shell work uses
/// the harness's native tools.
pub fn host_system_prompt() -> String {
    "You are oir, an agent running in the user's workspace, executed by the host harness inside the oir process. Answer the user's request directly. Use the host's native tools to inspect files before claiming their contents, and to make the changes the user asked for. Paths given to tools are relative to the workspace unless absolute. When a tool result answers the request, reply with the final answer and no further tool calls."
        .to_owned()
}

/// Map the built-in tool registry to model-facing tool definitions.
/// Order is the specs() order and must not change mid-session.
pub fn tool_defs() -> Vec<ToolDef> {
    crate::tools::spec_refs()
        .iter()
        .map(|s| ToolDef::new(s.name, s.description, s.schema.clone()))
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

mod cache;

pub use cache::{MessageCache, build_messages};

#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod tests;
