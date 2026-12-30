//! Direct JSON writer for the chat-completions request body (C-4).
//!
//! Builds the request body in one pass over the canonical messages,
//! borrowing text from the canonical Value instead of converting it into
//! an intermediate Value tree and serializing that copy (see chat.rs and
//! jsonout.rs).

use serde_json::Value;

use crate::kernel::llm::ToolDef;

use super::chat::push_messages;
use super::jsonout::{push_str, push_value};

pub(super) struct Body<'a> {
    pub(super) model: &'a str,
    pub(super) max_tokens_field: &'a str,
    pub(super) max_tokens: u32,
    pub(super) system_role: &'a str,
    pub(super) system: Option<&'a str>,
    pub(super) include_usage: bool,
    pub(super) prompt_cache_key: Option<&'a str>,
    pub(super) prompt_cache_retention: Option<&'a str>,
    pub(super) reasoning_effort: Option<&'a str>,
    pub(super) service_tier: Option<&'a str>,
    pub(super) tools: &'a [ToolDef],
}

/// Write the whole chat-completions request body.
pub(super) fn write_body(out: &mut Vec<u8>, messages: &Value, body: &Body<'_>) {
    out.push(b'{');
    out.push(b'"');
    out.extend_from_slice(body.max_tokens_field.as_bytes());
    out.extend_from_slice(b"\":");
    out.extend_from_slice(body.max_tokens.to_string().as_bytes());
    out.extend_from_slice(b",\"messages\":");
    push_messages(out, messages, body.system, body.system_role);
    out.extend_from_slice(b",\"model\":");
    push_str(out, body.model);
    let extras = [
        ("prompt_cache_key", body.prompt_cache_key),
        ("prompt_cache_retention", body.prompt_cache_retention),
        ("reasoning_effort", body.reasoning_effort),
        ("service_tier", body.service_tier),
    ];
    for (key, value) in extras {
        if let Some(value) = value {
            out.push(b',');
            push_str(out, key);
            out.push(b':');
            push_str(out, value);
        }
    }
    out.extend_from_slice(b",\"stream\":true");
    if body.include_usage {
        out.extend_from_slice(b",\"stream_options\":{\"include_usage\":true}");
    }
    if !body.tools.is_empty() {
        out.extend_from_slice(b",\"tools\":[");
        for (i, tool) in body.tools.iter().enumerate() {
            if i > 0 {
                out.push(b',');
            }
            out.extend_from_slice(b"{\"function\":{\"description\":");
            push_str(out, &tool.description);
            out.extend_from_slice(b",\"name\":");
            push_str(out, &tool.name);
            out.extend_from_slice(b",\"parameters\":");
            push_value(out, &tool.input_schema);
            out.extend_from_slice(b"},\"type\":\"function\"}");
        }
        out.push(b']');
    }
    out.push(b'}');
}
