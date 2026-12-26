//! Canonical Anthropic-shaped messages -> OpenAI chat messages (value tree).
//!
//! Kept as the public reference conversion (and test oracle for the direct
//! writer in emit.rs/chat.rs); build_request no longer calls it.

use serde_json::{Value, json};

/// Convert Anthropic-shaped canonical messages to OpenAI chat messages.
pub fn convert_messages(messages: &Value) -> Value {
    let Some(arr) = messages.as_array() else {
        return json!([]);
    };
    let mut out = Vec::new();
    for msg in arr {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        let content = msg.get("content");
        let mut text_parts: Vec<String> = Vec::new();
        let mut tool_calls: Vec<Value> = Vec::new();
        let mut tool_results: Vec<Value> = Vec::new();
        let mut tool_media: Vec<Value> = Vec::new();
        let mut reasoning_parts: Vec<String> = Vec::new();
        let mut content_parts: Vec<Value> = Vec::new();
        let mut has_image = false;
        match content {
            Some(Value::String(s)) => text_parts.push(s.clone()),
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    match block.get("type").and_then(Value::as_str) {
                        Some("thinking") => {
                            if let Some(t) = block.get("thinking").and_then(Value::as_str) {
                                reasoning_parts.push(t.to_owned());
                            }
                        }
                        Some("tool_use") => {
                            let id = block
                                .get("id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            let name = block
                                .get("name")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            let args = block
                                .get("input")
                                .map_or_else(|| "{}".to_owned(), Value::to_string);
                            tool_calls.push(json!({
                                "id": id,
                                "type": "function",
                                "function": {"name": name, "arguments": args},
                            }));
                        }
                        Some("tool_result") => {
                            let tool_call_id = block
                                .get("tool_use_id")
                                .and_then(Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            let mut text = match block.get("content") {
                                Some(Value::String(s)) => s.clone(),
                                Some(Value::Array(parts)) => parts
                                    .iter()
                                    .filter_map(|p| p.get("text").and_then(Value::as_str))
                                    .collect::<String>(),
                                _ => String::new(),
                            };
                            // Tool messages are text-only, so images the tool
                            // returned follow the results as a user message
                            // (shape from oi src/wire/completions.zig).
                            let images = block.get("images").and_then(Value::as_array);
                            let image_count = images.map_or(0, Vec::len);
                            if image_count > 0 {
                                let noun = if image_count == 1 { "image" } else { "images" };
                                text.push_str(&format!(
                                    "\n[{image_count} {noun} attached in the next message]"
                                ));
                                tool_media.push(json!({
                                    "type": "text",
                                    "text": format!("Media returned by tool call {tool_call_id}:"),
                                }));
                                for img in images.into_iter().flatten() {
                                    let media_type =
                                        img.get("media_type").and_then(Value::as_str).unwrap_or("");
                                    let data =
                                        img.get("data").and_then(Value::as_str).unwrap_or("");
                                    tool_media.push(json!({
                                        "type": "image_url",
                                        "image_url": {"url": format!("data:{media_type};base64,{data}")},
                                    }));
                                }
                            }
                            tool_results.push(json!({
                                "role": "tool",
                                "tool_call_id": tool_call_id,
                                "content": text,
                            }));
                        }
                        // Canonical anthropic-shaped image block (OIR-108):
                        // a user message carrying media_read's image plus
                        // its query becomes an image_url data-URL part.
                        Some("image") => {
                            has_image = true;
                            let source = block.get("source").cloned().unwrap_or(json!({}));
                            let media_type = source
                                .get("media_type")
                                .and_then(Value::as_str)
                                .unwrap_or("");
                            let data = source.get("data").and_then(Value::as_str).unwrap_or("");
                            content_parts.push(json!({
                                "type": "image_url",
                                "image_url": {"url": format!("data:{media_type};base64,{data}")},
                            }));
                        }
                        _ => {
                            if let Some(t) = block.get("text").and_then(Value::as_str) {
                                text_parts.push(t.to_owned());
                                content_parts.push(json!({"type": "text", "text": t}));
                            }
                        }
                    }
                }
            }
            Some(other) => {
                return json!([{"role": role, "content": other.to_string()}]);
            }
            None => {}
        }
        for tr in tool_results {
            out.push(tr);
        }
        if !tool_media.is_empty() {
            out.push(json!({"role": "user", "content": tool_media}));
        }
        if !tool_calls.is_empty() || !text_parts.is_empty() || !reasoning_parts.is_empty() {
            let content = if has_image {
                json!(content_parts)
            } else {
                json!(text_parts.join(""))
            };
            let mut m = json!({"role": role, "content": content});
            if !tool_calls.is_empty() {
                m["tool_calls"] = json!(tool_calls);
            }
            if !reasoning_parts.is_empty() {
                m["reasoning_content"] = json!(reasoning_parts.join(""));
            }
            out.push(m);
        }
    }
    json!(out)
}
