//! Canonical messages -> chat-completions messages (C-4 direct writer).
//!
//! Mirrors convert_messages block for block, but emits JSON in place
//! instead of building a Value tree: every text fragment is borrowed,
//! and tool input schemas go through serde_json::to_writer.

use std::borrow::Cow;

use serde_json::Value;

use super::jsonout::{push_joined, push_str};

fn sep(out: &mut Vec<u8>, first: &mut bool) {
    if *first {
        *first = false;
    } else {
        out.push(b',');
    }
}

/// The chat messages array: the system message (if any) first, then each
/// canonical message converted like convert_messages did.
pub(super) fn push_messages(out: &mut Vec<u8>, messages: &Value, system: Option<&str>, role: &str) {
    out.push(b'[');
    let mut first = true;
    if let Some(text) = system {
        out.extend_from_slice(b"{\"content\":");
        push_str(out, text);
        out.extend_from_slice(b",\"role\":");
        push_str(out, role);
        out.push(b'}');
        first = false;
    }
    let Some(arr) = messages.as_array() else {
        out.push(b']');
        return;
    };
    // convert_messages returned this one message alone when its content was
    // neither a string nor an array.
    let fallback = arr.iter().position(|m| {
        m.get("content")
            .is_some_and(|c| !c.is_string() && !c.is_array())
    });
    if let Some(msg) = fallback.and_then(|idx| arr.get(idx)) {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        let content = msg.get("content").map_or_default(Value::to_string);
        sep(out, &mut first);
        out.extend_from_slice(b"{\"content\":");
        push_str(out, &content);
        out.extend_from_slice(b",\"role\":");
        push_str(out, role);
        out.push(b'}');
        out.push(b']');
        return;
    }
    for msg in arr {
        push_message(out, &mut first, msg);
    }
    out.push(b']');
}
enum Part<'a> {
    Text(&'a str),
    Image { media_type: &'a str, data: &'a str },
}

struct ToolUse<'a> {
    id: &'a str,
    name: &'a str,
    arguments: String,
}

struct ToolResult<'a> {
    tool_use_id: &'a str,
    text: Cow<'a, str>,
    images: Vec<(&'a str, &'a str)>,
}

/// One canonical message: its tool results first, then the media follow-up
/// user message, then the assistant/user message itself.
fn push_message(out: &mut Vec<u8>, first: &mut bool, msg: &Value) {
    let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
    let mut text_parts: Vec<&str> = Vec::new();
    let mut content_parts: Vec<Part<'_>> = Vec::new();
    let mut tool_calls: Vec<ToolUse<'_>> = Vec::new();
    let mut tool_results: Vec<ToolResult<'_>> = Vec::new();
    let mut reasoning: Vec<&str> = Vec::new();
    let mut has_image = false;
    match msg.get("content") {
        Some(Value::String(s)) => text_parts.push(s.as_str()),
        Some(Value::Array(blocks)) => {
            for block in blocks {
                match block.get("type").and_then(Value::as_str) {
                    Some("thinking") => {
                        if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                            reasoning.push(t);
                        }
                    }
                    Some("tool_use") => {
                        let id = block.get("id").and_then(Value::as_str).unwrap_or("");
                        let name = block.get("name").and_then(Value::as_str).unwrap_or("");
                        let arguments = block
                            .get("input")
                            .map_or_else(|| "{}".to_owned(), Value::to_string);
                        tool_calls.push(ToolUse {
                            id,
                            name,
                            arguments,
                        });
                    }
                    Some("tool_result") => push_tool_result(&mut tool_results, block),
                    Some("image") => {
                        has_image = true;
                        let source = block.get("source");
                        let media_type = source
                            .and_then(|s| s.get("media_type"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        let data = source
                            .and_then(|s| s.get("data"))
                            .and_then(Value::as_str)
                            .unwrap_or("");
                        content_parts.push(Part::Image { media_type, data });
                    }
                    _ => {
                        if let Some(t) = block.get("text").and_then(Value::as_str) {
                            text_parts.push(t);
                            content_parts.push(Part::Text(t));
                        }
                    }
                }
            }
        }
        _ => {}
    }
    for tr in &tool_results {
        sep(out, first);
        out.extend_from_slice(b"{\"content\":");
        push_str(out, &tr.text);
        out.extend_from_slice(b",\"role\":\"tool\",\"tool_call_id\":");
        push_str(out, tr.tool_use_id);
        out.push(b'}');
    }
    if tool_results.iter().any(|tr| !tr.images.is_empty()) {
        sep(out, first);
        out.extend_from_slice(b"{\"content\":[");
        let mut part_first = true;
        for tr in &tool_results {
            if tr.images.is_empty() {
                continue;
            }
            if part_first {
                part_first = false;
            } else {
                out.push(b',');
            }
            let label = format!("Media returned by tool call {}:", tr.tool_use_id);
            out.extend_from_slice(b"{\"text\":");
            push_str(out, &label);
            out.extend_from_slice(b",\"type\":\"text\"}");
            for (media_type, data) in &tr.images {
                out.push(b',');
                push_image_part(out, media_type, data);
            }
        }
        out.extend_from_slice(b"],\"role\":\"user\"}");
    }
    if !tool_calls.is_empty() || !text_parts.is_empty() || !reasoning.is_empty() {
        sep(out, first);
        out.extend_from_slice(b"{\"content\":");
        if has_image {
            out.push(b'[');
            for (i, part) in content_parts.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                match part {
                    Part::Text(t) => {
                        out.extend_from_slice(b"{\"text\":");
                        push_str(out, t);
                        out.extend_from_slice(b",\"type\":\"text\"}");
                    }
                    Part::Image { media_type, data } => {
                        push_image_part(out, media_type, data);
                    }
                }
            }
            out.push(b']');
        } else {
            push_joined(out, &text_parts);
        }
        if !reasoning.is_empty() {
            out.extend_from_slice(b",\"reasoning_content\":");
            push_joined(out, &reasoning);
        }
        out.extend_from_slice(b",\"role\":");
        push_str(out, role);
        if !tool_calls.is_empty() {
            out.extend_from_slice(b",\"tool_calls\":[");
            for (i, tc) in tool_calls.iter().enumerate() {
                if i > 0 {
                    out.push(b',');
                }
                out.extend_from_slice(b"{\"function\":{\"arguments\":");
                push_str(out, &tc.arguments);
                out.extend_from_slice(b",\"name\":");
                push_str(out, tc.name);
                out.extend_from_slice(b"},\"id\":");
                push_str(out, tc.id);
                out.extend_from_slice(b",\"type\":\"function\"}");
            }
            out.push(b']');
        }
        out.push(b'}');
    }
}

fn push_tool_result<'a>(results: &mut Vec<ToolResult<'a>>, block: &'a Value) {
    let tool_use_id = block
        .get("tool_use_id")
        .and_then(Value::as_str)
        .unwrap_or("");
    let base: Cow<'a, str> = match block.get("content") {
        Some(Value::String(s)) => Cow::Borrowed(s.as_str()),
        Some(Value::Array(parts)) => Cow::Owned(
            parts
                .iter()
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<String>(),
        ),
        _ => Cow::Borrowed(""),
    };
    let images: Vec<(&str, &str)> = block
        .get("images")
        .and_then(Value::as_array)
        .map_or_default(|list| {
            list.iter()
                .map(|img| {
                    (
                        img.get("media_type").and_then(Value::as_str).unwrap_or(""),
                        img.get("data").and_then(Value::as_str).unwrap_or(""),
                    )
                })
                .collect()
        });
    let text = if images.is_empty() {
        base
    } else {
        let count = images.len();
        let noun = if count == 1 { "image" } else { "images" };
        Cow::Owned(format!(
            "{base}\n[{count} {noun} attached in the next message]"
        ))
    };
    results.push(ToolResult {
        tool_use_id,
        text,
        images,
    });
}

fn push_image_part(out: &mut Vec<u8>, media_type: &str, data: &str) {
    out.extend_from_slice(b"{\"image_url\":{\"url\":");
    let url = format!("data:{media_type};base64,{data}");
    push_str(out, &url);
    out.extend_from_slice(b"},\"type\":\"image_url\"}");
}
