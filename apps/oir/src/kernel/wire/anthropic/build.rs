use crate::kernel::wire::json::{serialize, sval};
use serde_json::json;

use super::API_VERSION;
use crate::kernel::catalog::{FastMode, ModelSpec};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, WireRequest, resolve_effort, wire_headers, wire_request,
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
            let __c1 = obj.get("content").and_then(serde_json::Value::as_str);
            let text = __c1.unwrap_or_default().to_owned();
            let mut parts: Vec<serde_json::Value> = Vec::new();
            if !text.is_empty() {
                parts.push(json!({ "type": "text", "text": text }));
            }
            for img in images {
                parts.push(json!({
                    "type":"image",
                    "source":{
                        "type":"base64", "media_type":img["media_type"].clone(),
                        "data":img["data"].clone(),
                    },
                }));
            }
            obj.insert("content".to_owned(), serde_json::Value::Array(parts));
        }
    }
    messages
}

fn cache_marker(retention: CacheRetention, supports_long: bool) -> serde_json::Value {
    let mut marker = json!({"type": "ephemeral"});
    if retention == CacheRetention::Long && supports_long {
        marker["ttl"] = json!("1h");
    }
    marker
}

/// Pi marker on the last user/system message's last content block.
fn mark_last_message(messages: &mut serde_json::Value, marker: &serde_json::Value) {
    let Some(last) = messages.as_array_mut().and_then(|blocks| blocks.last_mut()) else {
        return;
    };
    let role = sval(last, "role");
    if role != "user" && role != "system" {
        return;
    }
    let Some(content) = last.get_mut("content").map(std::mem::take) else {
        return;
    };
    match content {
        serde_json::Value::String(text) => {
            last["content"] =
                json!([{"type": "text", "text": text, "cache_control": marker.clone()}]);
        }
        serde_json::Value::Array(mut blocks) => {
            if let Some(block) = blocks.last_mut() {
                let ty = sval(block, "type");
                if ["text", "image", "tool_result"].contains(&ty) {
                    block["cache_control"] = marker.clone();
                }
            }
            last["content"] = serde_json::Value::Array(blocks);
        }
        other => {
            last["content"] = other;
        }
    }
}

/// Build POST {base_url}/messages with stream=true.
pub fn build_request(
    model: &ModelSpec,
    key: &str,
    req: &Request,
    opts: &WireOptions,
) -> Result<WireRequest, WireError> {
    let retention = opts.cache_retention;
    let marker = (retention != CacheRetention::None)
        .then(|| cache_marker(retention, model.caps.compat.supports_long_cache_retention));
    let mut messages = embed_tool_result_images(&req.messages);
    if let Some(marker) = &marker {
        mark_last_message(&mut messages, marker);
    }
    let mut body =
        json!({"model":model.id,"max_tokens":req.max_tokens,"stream":true,"messages":messages,});
    if let Some(system) = req.system.as_deref().filter(|s| !s.is_empty()) {
        match &marker {
            None => body["system"] = json!(system),
            Some(marker) => {
                body["system"] =
                    json!([{"type":"text","text":system,"cache_control":marker.clone(),}]);
            }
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
        let mut tools: Vec<serde_json::Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({"name":t
        .name,"description":t.description,"input_schema":t.input_schema,})
            })
            .collect();
        if let (Some(marker), Some(last)) = (&marker, tools.last_mut()) {
            last["cache_control"] = marker.clone();
        }
        body["tools"] = json!(tools);
    }
    let bytes = serialize(&body)?;
    let headers = wire_headers(
        &[("anthropic-version", API_VERSION), ("x-api-key", key)],
        &model.caps.compat,
        WireKind::Anthropic,
        opts,
    );
    Ok(wire_request(model, "messages", headers, bytes))
}
