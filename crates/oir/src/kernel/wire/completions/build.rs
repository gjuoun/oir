use serde_json::{Value, json};

use crate::kernel::catalog::{FastMode, ModelSpec};
use crate::kernel::config::PromptCache;
use crate::kernel::llm::{Request, ToolDef};
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, WireRequest, fast_tier, first_line, resolve_effort,
    session_headers,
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
    // Tools are serialized by borrow at the end (BodyWithTools) instead
    // of being cloned into the body Value tree (OIR-73).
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
    let bytes = serde_json::to_vec(&BodyWithTools {
        body: &body,
        tools: &req.tools,
    })
    .map_err(|e| WireError::new(format!("serialize request: {e}"), false))?;
    let mut headers = vec![
        ("content-type".to_owned(), "application/json".to_owned()),
        ("accept".to_owned(), "text/event-stream".to_owned()),
        ("authorization".to_owned(), format!("Bearer {key}")),
    ];
    headers.extend(session_headers(
        &model.caps.compat,
        WireKind::Completions,
        &opts.cache_key,
    ));
    Ok(WireRequest {
        url: format!("{}/chat/completions", model.base_url.trim_end_matches('/')),
        headers,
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

/// Body map plus tools serialized by borrow: tool schemas serialize in
/// place from the shared tool defs instead of being cloned into a
/// fresh Value tree per request (OIR-73).
struct BodyWithTools<'a> {
    body: &'a Value,
    tools: &'a [ToolDef],
}

impl serde::Serialize for BodyWithTools<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeMap as _;
        let extra = usize::from(!self.tools.is_empty());
        let len = self.body.as_object().map_or(0, serde_json::Map::len) + extra;
        let mut map = serializer.serialize_map(Some(len))?;
        if let Some(obj) = self.body.as_object() {
            for (k, v) in obj {
                map.serialize_entry(k, v)?;
            }
        }
        if !self.tools.is_empty() {
            map.serialize_entry("tools", &BorrowedTools(self.tools))?;
        }
        map.end()
    }
}

struct BorrowedTools<'a>(&'a [ToolDef]);

impl serde::Serialize for BorrowedTools<'_> {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        use serde::ser::SerializeSeq as _;
        let mut seq = serializer.serialize_seq(Some(self.0.len()))?;
        for t in self.0 {
            seq.serialize_element(&FnTool {
                type_: "function",
                function: FnDef {
                    name: &t.name,
                    description: &t.description,
                    parameters: &t.input_schema,
                },
            })?;
        }
        seq.end()
    }
}

#[derive(serde::Serialize)]
struct FnTool<'a> {
    #[serde(rename = "type")]
    type_: &'a str,
    function: FnDef<'a>,
}

#[derive(serde::Serialize)]
struct FnDef<'a> {
    name: &'a str,
    description: &'a str,
    parameters: &'a Value,
}
