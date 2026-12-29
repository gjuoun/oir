use serde_json::{Map, Value, json};

use crate::kernel::catalog::ModelSpec;
use crate::kernel::llm::Request;
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, WireRequest, resolve_effort, session_headers,
};

fn tool_result_text(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts
            .iter()
            .filter_map(|p| p.get("text").and_then(Value::as_str))
            .collect(),
        _ => String::new(),
    }
}

/// Gemini rejects JSON Schema meta keywords and required entries naming
/// undeclared properties; drop both, recursively.
pub fn clean_schema(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut out = Map::new();
            for (k, v) in map {
                if k == "$schema" || k == "$id" || k == "$comment" {
                    continue;
                }
                out.insert(k.clone(), clean_schema(v));
            }
            if let Some(Value::Array(req)) = out.get("required").cloned() {
                let props = out.get("properties").and_then(Value::as_object);
                let kept: Vec<Value> = req
                    .into_iter()
                    .filter(|r| {
                        r.as_str()
                            .is_some_and(|s| props.is_some_and(|p| p.contains_key(s)))
                    })
                    .collect();
                if kept.is_empty() {
                    out.remove("required");
                } else {
                    out.insert("required".to_owned(), Value::Array(kept));
                }
            }
            Value::Object(out)
        }
        Value::Array(xs) => Value::Array(xs.iter().map(clean_schema).collect()),
        other => other.clone(),
    }
}

/// Convert canonical messages to Gemini contents; tool-result names are
/// recovered from preceding tool_use blocks by id.
pub fn convert_contents(messages: &Value) -> Value {
    let Some(arr) = messages.as_array() else {
        return json!([]);
    };
    let mut names: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut out = Vec::new();
    for msg in arr {
        let role = msg.get("role").and_then(Value::as_str).unwrap_or("user");
        let blocks: Vec<Value> = match msg.get("content") {
            Some(Value::String(s)) => vec![json!({"type": "text", "text": s})],
            Some(Value::Array(bs)) => bs.clone(),
            _ => Vec::new(),
        };
        let mut parts = Vec::new();
        for block in &blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(t) = block.get("text").and_then(Value::as_str)
                        && !t.is_empty()
                    {
                        parts.push(json!({"text": t}));
                    }
                }
                // Canonical anthropic-shaped image block (OIR-108):
                // media_read's fresh request carries image + query.
                Some("image") => {
                    let source = block.get("source").cloned().unwrap_or(json!({}));
                    parts.push(json!({
                        "inlineData": {
                            "mimeType": source.get("media_type").and_then(Value::as_str).unwrap_or(""),
                            "data": source.get("data").and_then(Value::as_str).unwrap_or(""),
                        }
                    }));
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
                    names.insert(id, name.clone());
                    let args = block.get("input").cloned().unwrap_or_else(|| json!({}));
                    parts.push(json!({"functionCall": {"name": name, "args": args}}));
                }
                Some("tool_result") => {
                    let id = block
                        .get("tool_use_id")
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    let name = names.get(id).map_or("tool", String::as_str);
                    let text = tool_result_text(block);
                    let resp = if block
                        .get("is_error")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        json!({"error": text})
                    } else {
                        json!({"output": text})
                    };
                    parts.push(json!({"functionResponse": {"name": name, "response": resp}}));
                    // media the tool returned follows its response as inline
                    // data parts in the same turn (shape from oi
                    // src/wire/gemini.zig)
                    if let Some(images) = block.get("images").and_then(Value::as_array) {
                        for img in images {
                            parts.push(json!({
                                "inlineData": {
                                    "mimeType": img.get("media_type").and_then(Value::as_str).unwrap_or(""),
                                    "data": img.get("data").and_then(Value::as_str).unwrap_or(""),
                                }
                            }));
                        }
                    }
                }
                _ => {}
            }
        }
        if !parts.is_empty() {
            out.push(
                json!({"role": if role == "assistant" { "model" } else { "user" }, "parts": parts}),
            );
        }
    }
    json!(out)
}

/// Build POST {base_url}/models/{id}:streamGenerateContent?alt=sse.
pub fn build_request(
    model: &ModelSpec,
    key: &str,
    req: &Request,
    opts: &WireOptions,
) -> Result<WireRequest, WireError> {
    let mut body = json!({
        "contents": convert_contents(&req.messages),
        "generationConfig": {"maxOutputTokens": req.max_tokens},
    });
    if let Some(system) = req.system.as_deref().filter(|s| !s.is_empty()) {
        body["systemInstruction"] = json!({"parts": [{"text": system}]});
    }
    if !req.tools.is_empty() {
        let decls: Vec<Value> = req
            .tools
            .iter()
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": t.description,
                    "parametersJsonSchema": clean_schema(&t.input_schema),
                })
            })
            .collect();
        body["tools"] = json!([{"functionDeclarations": decls}]);
    }
    if model.caps.reasoning {
        let mut thinking = json!({"includeThoughts": true});
        if model.caps.efforts.is_empty() && model.caps.thinking_level_map.is_empty() {
            // Gemini 2.5 family: dynamic thinking budget.
            thinking["thinkingBudget"] = json!(-1);
        } else {
            // Gemini 3+: discrete effort levels (enum names, uppercase).
            let effort = resolve_effort(model, &opts.effort);
            if !effort.is_empty() {
                thinking["thinkingLevel"] = json!(effort.to_ascii_uppercase());
            }
        }
        body["generationConfig"]["thinkingConfig"] = thinking;
    }
    let bytes = serde_json::to_vec(&body)
        .map_err(|e| WireError::new(format!("serialize request: {e}"), false))?;
    let mut headers = vec![
        ("content-type".to_owned(), "application/json".to_owned()),
        ("accept".to_owned(), "text/event-stream".to_owned()),
        ("x-goog-api-key".to_owned(), key.to_owned()),
    ];
    headers.extend(session_headers(
        &model.caps.compat,
        WireKind::Gemini,
        &opts.cache_key,
        opts.cache_retention,
    ));
    Ok(WireRequest {
        url: format!(
            "{}/models/{}:streamGenerateContent?alt=sse",
            model.base_url.trim_end_matches('/'),
            model.id
        ),
        headers,
        body: bytes,
    })
}
