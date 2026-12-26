use serde_json::json;

use super::api_version;
use crate::kernel::catalog::{FastMode, ModelSpec};
use crate::kernel::config::PromptCache;
use crate::kernel::llm::Request;
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, WireRequest, resolve_effort, session_headers,
};

/// Move a tool_result's `images` into its content array: the text becomes
/// a text block, each image a base64 source block, and the `images` key is
/// dropped (shape from oi `src/wire/anthropic.zig`). Results without images
/// keep their plain string content.
fn embed_tool_result_images(messages: &serde_json::Value) -> serde_json::Value {
    let mut messages = messages.clone();
    let Some(msgs) = messages.as_array_mut() else {
        return messages;
    };
    for msg in msgs {
        let Some(blocks) = msg
            .get_mut("content")
            .and_then(serde_json::Value::as_array_mut)
        else {
            continue;
        };
        for blk in blocks.iter_mut() {
            let Some(obj) = blk.as_object_mut() else {
                continue;
            };
            if obj.get("type").and_then(serde_json::Value::as_str) != Some("tool_result") {
                continue;
            }
            let Some(images) = obj.remove("images") else {
                continue;
            };
            let Some(images) = images.as_array() else {
                continue;
            };
            if images.is_empty() {
                continue;
            }
            let text = obj
                .get("content")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default()
                .to_owned();
            let mut parts: Vec<serde_json::Value> = Vec::new();
            if !text.is_empty() {
                parts.push(json!({ "type": "text", "text": text }));
            }
            for img in images {
                parts.push(json!({
                    "type": "image",
                    "source": {
                        "type": "base64",
                        "media_type": img["media_type"].clone(),
                        "data": img["data"].clone(),
                    },
                }));
            }
            obj.insert("content".to_owned(), serde_json::Value::Array(parts));
        }
    }
    messages
}

fn cache_marker(prompt_cache: PromptCache) -> serde_json::Value {
    let mut marker = json!({"type": "ephemeral"});
    if prompt_cache == PromptCache::OneHour {
        marker["ttl"] = json!("1h");
    }
    marker
}

/// Build POST {base_url}/messages with stream=true.
pub fn build_request(
    model: &ModelSpec,
    key: &str,
    req: &Request,
    opts: &WireOptions,
) -> Result<WireRequest, WireError> {
    let messages = embed_tool_result_images(&req.messages);
    let mut body = json!({
        "model": model.id,
        "max_tokens": req.max_tokens,
        "stream": true,
        "messages": messages,
    });
    if let Some(system) = req.system.as_deref().filter(|s| !s.is_empty()) {
        if opts.prompt_cache == PromptCache::Off {
            body["system"] = json!(system);
        } else {
            // Explicit breakpoint on the static prefix (system prompt) plus
            // the automatic tail breakpoint, matching oi.
            let marker = cache_marker(opts.prompt_cache);
            body["system"] = json!([{
                "type": "text",
                "text": system,
                "cache_control": marker.clone(),
            }]);
            body["cache_control"] = marker;
        }
    }
    if model.caps.reasoning {
        let effort = resolve_effort(model, &opts.effort);
        if !effort.is_empty() {
            body["output_config"] = json!({"effort": effort});
        }
    }
    if opts.fast && model.caps.fast == FastMode::Speed {
        body["speed"] = json!("fast");
    }
    if !req.tools.is_empty() {
        body["tools"] = json!(
            req.tools
                .iter()
                .map(|t| json!({
                    "name": t.name,
                    "description": t.description,
                    "input_schema": t.input_schema,
                }))
                .collect::<Vec<_>>()
        );
    }
    let bytes = serde_json::to_vec(&body)
        .map_err(|e| WireError::new(format!("serialize request: {e}"), false))?;
    let mut headers = vec![
        ("content-type".to_owned(), "application/json".to_owned()),
        ("accept".to_owned(), "text/event-stream".to_owned()),
        ("anthropic-version".to_owned(), api_version.to_owned()),
        ("x-api-key".to_owned(), key.to_owned()),
    ];
    headers.extend(session_headers(
        &model.caps.compat,
        WireKind::Anthropic,
        &opts.cache_key,
    ));
    Ok(WireRequest {
        url: format!("{}/messages", model.base_url.trim_end_matches('/')),
        headers,
        body: bytes,
    })
}
