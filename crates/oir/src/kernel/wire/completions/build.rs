use serde_json::{Value, json};

use crate::kernel::catalog::{FastMode, ModelSpec};
use crate::kernel::config::PromptCache;
use crate::kernel::llm::Request;
use crate::kernel::wire::{
    WireError, WireOptions, WireRequest, fast_tier, first_line, resolve_effort,
};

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
                        _ => {
                            if let Some(t) = block.get("text").and_then(Value::as_str) {
                                text_parts.push(t.to_owned());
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
            let mut m = json!({"role": role, "content": text_parts.join("")});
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

/// Build POST {base_url}/chat/completions with stream=true and usage.
pub fn build_request(
    model: &ModelSpec,
    key: &str,
    req: &Request,
    opts: &WireOptions,
) -> Result<WireRequest, WireError> {
    let mut messages = convert_messages(&req.messages);
    if let Some(system) = req.system.as_deref().filter(|s| !s.is_empty())
        && let Some(arr) = messages.as_array_mut()
    {
        let role = if model.caps.compat.supports_developer_role {
            "developer"
        } else {
            "system"
        };
        arr.insert(0, json!({"role": role, "content": system}));
    }
    let mut body = json!({
        "model": model.id,
        "stream": true,
        "messages": messages,
    });
    if model.caps.compat.supports_usage_in_streaming {
        body["stream_options"] = json!({"include_usage": true});
    }
    body[model.caps.compat.max_tokens_field.as_str()] = json!(req.max_tokens);
    if !req.tools.is_empty() {
        body["tools"] = json!(
            req.tools
                .iter()
                .map(|t| json!({
                    "type": "function",
                    "function": {
                        "name": t.name,
                        "description": t.description,
                        "parameters": t.input_schema,
                    },
                }))
                .collect::<Vec<_>>()
        );
    }
    if opts.prompt_cache != PromptCache::Off && !opts.cache_key.is_empty() {
        body["prompt_cache_key"] = json!(first_line(&opts.cache_key, 64));
        if opts.prompt_cache == PromptCache::OneHour {
            body["prompt_cache_retention"] = json!("24h");
        }
    }
    if model.caps.reasoning && model.caps.compat.supports_reasoning_effort {
        let effort = resolve_effort(model, &opts.effort);
        if !effort.is_empty() {
            body["reasoning_effort"] = json!(effort);
        }
    }
    if opts.fast && model.caps.fast == FastMode::ServiceTier {
        body["service_tier"] = json!(fast_tier(model));
    }
    let bytes = serde_json::to_vec(&body)
        .map_err(|e| WireError::new(format!("serialize request: {e}"), false))?;
    Ok(WireRequest {
        url: format!("{}/chat/completions", model.base_url.trim_end_matches('/')),
        headers: vec![
            ("content-type".to_owned(), "application/json".to_owned()),
            ("accept".to_owned(), "text/event-stream".to_owned()),
            ("authorization".to_owned(), format!("Bearer {key}")),
        ],
        body: bytes,
    })
}

pub fn map_finish_reason(finish_reason: &str) -> &'static str {
    match finish_reason {
        "tool_calls" | "function_call" => "tool_use",
        "length" => "max_tokens",
        "content_filter" => "refusal",
        _ => "end_turn",
    }
}
