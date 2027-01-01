use crate::kernel::wire::json::{bval, serialize, sown, sval, sval_opt};
use serde_json::{Value, json};

use crate::kernel::catalog::PromptCacheKeyMode;
use crate::kernel::catalog::{FastMode, ModelSpec};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, WireRequest, fast_tier, first_line, long_cache_retention,
    resolve_effort, wire_headers, wire_request,
};

/// One tool_result as a function_call_output item. Without images the
/// output is the plain string; with images it becomes a parts list of
/// input_text plus input_image data URLs (shape from oi
/// src/wire/responses.zig).
fn function_call_output(block: &Value) -> Value {
    let mut text = content_text(block);
    if bval(block, "is_error") {
        text = format!("[tool error]\n{text}");
    }
    let images = block.get("images").and_then(Value::as_array);
    let output = if images.map_or(0, Vec::len) == 0 {
        json!(text)
    } else {
        let mut parts: Vec<Value> = Vec::new();
        if !text.is_empty() {
            parts.push(json!({"type": "input_text", "text": text}));
        }
        for img in images.into_iter().flatten() {
            let media_type = sval(img, "media_type");
            let data = sval(img, "data");
            parts.push(json!({"type":"input_image","image_url":format!("data:{media_type};base64,{data}"),}));
        }
        json!(parts)
    };
    json!({"type":"function_call_output","call_id":sval(block,"tool_use_id"),"output":output,})
}

fn content_text(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts.iter().filter_map(|p| sval_opt(p, "text")).collect(),
        _ => sown(block, "text"),
    }
}

/// Convert Anthropic-shaped canonical messages to Responses input items.
pub fn convert_input(messages: &Value) -> Value {
    let Some(arr) = messages.as_array() else {
        return json!([]);
    };
    let mut out = Vec::new();
    for msg in arr {
        let role = sval_opt(msg, "role").unwrap_or("user");
        let blocks: Vec<Value> = match msg.get("content") {
            Some(Value::String(s)) => vec![json!({"type": "text", "text": s})],
            Some(Value::Array(bs)) => bs.clone(),
            _ => Vec::new(),
        };
        if role == "user" {
            let mut parts: Vec<Value> = Vec::new();
            for block in &blocks {
                match sval_opt(block, "type") {
                    Some("text") => {
                        if let Some(t) = sval_opt(block, "text") {
                            parts.push(json!({"type": "input_text", "text": t}));
                        }
                    }
                    // Canonical anthropic-shaped image block (OIR-108):
                    // media_read's fresh request carries image + query.
                    Some("image") => {
                        let source = block.get("source").cloned().unwrap_or(json!({}));
                        let media_type = sval(&source, "media_type");
                        let data = sval(&source, "data");
                        parts.push(json!({
                            "type":"input_image",
                            "image_url":format!("data:{media_type};base64,{data}"),
                        }));
                    }
                    Some("tool_result") => {
                        out.push(function_call_output(block));
                    }
                    _ => {}
                }
            }
            if !parts.is_empty() {
                out.push(json!({"role": "user", "content": parts}));
            }
        } else {
            for block in &blocks {
                match sval_opt(block, "type") {
                    Some("text") => {
                        let text = sval(block, "text");
                        if !text.is_empty() {
                            out.push(json!({
                                "type":"message", "role":"assistant",
                                "content":[{"type":"output_text","text":text}],
                                "status":"completed",
                            }));
                        }
                    }
                    Some("tool_use") => {
                        let args = block
                            .get("input")
                            .map_or_else(|| "{}".to_owned(), Value::to_string);
                        out.push(json!({
                            "type":"function_call", "call_id":sval(block,"id"),
                            "name":sval(block,"name"), "arguments":args,
                        }));
                    }
                    Some("tool_result") => {
                        out.push(function_call_output(block));
                    }
                    _ => {}
                }
            }
        }
    }
    json!(out)
}

/// Build POST {base_url}/responses with stream=true, store=false.
pub fn build_request(
    model: &ModelSpec,
    key: &str,
    req: &Request,
    opts: &WireOptions,
) -> Result<WireRequest, WireError> {
    let mut body = json!({"model":model.id, "stream":true, "store":false, "max_output_tokens":req
    .max_tokens, "parallel_tool_calls":true, "input":convert_input(&req.messages),});
    if let Some(system) = req.system.as_deref().filter(|s| !s.is_empty()) {
        body["instructions"] = json!(system);
    }
    if !req.tools.is_empty() {
        body["tools"] = json!(req.tools .iter().map(|t| json!({"type":"function","name":t.name,"description":t.description,"parameters":t.input_schema,"strict":model.caps.compat.supports_strict_mode,})).collect::<Vec<_>>());
        body["tool_choice"] = json!("auto");
    }
    if opts.cache_retention != CacheRetention::None
        && !opts.cache_key.is_empty()
        && model.caps.compat.prompt_cache_key_mode != PromptCacheKeyMode::Disabled
    {
        body["prompt_cache_key"] = json!(first_line(&opts.cache_key, 64));
    }
    if let Some(retention) = long_cache_retention(opts.cache_retention, &model.caps.compat) {
        body["prompt_cache_retention"] = json!(retention);
    }
    if model.caps.reasoning {
        let effort = resolve_effort(model, &opts.effort);
        if !effort.is_empty() {
            body["reasoning"] = json!({"effort": effort});
        }
    }
    if opts.fast && model.caps.fast == FastMode::ServiceTier {
        body["service_tier"] = json!(fast_tier(model));
    }
    let bytes = serialize(&body)?;
    let auth = format!("Bearer {key}");
    let headers = wire_headers(
        &[("authorization", &auth)],
        &model.caps.compat,
        WireKind::Responses,
        opts,
    );
    Ok(wire_request(model, "responses", headers, bytes))
}
