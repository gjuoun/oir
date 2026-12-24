use serde_json::Value;

use super::protocol::McpCallResult;
use super::rpc::first_line;

pub(super) fn render_resource_list(entries: &[(String, Value)]) -> String {
    let mut out = String::new();
    for (server, value) in entries {
        for res in value
            .get("resources")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let uri = res.get("uri").and_then(Value::as_str).unwrap_or("");
            out.push_str(&format!("- [{server}] {uri}"));
            if let Some(name) = res
                .get("name")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                out.push_str(&format!(" ({name})"));
            }
            if let Some(mime) = res
                .get("mimeType")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                out.push_str(&format!(" {mime}"));
            }
            if let Some(desc) = res
                .get("description")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                out.push_str(&format!(": {}", first_line(desc)));
            }
            out.push('\n');
        }
    }
    if out.is_empty() {
        out.push_str("No resources.\n");
    }
    out
}

pub(super) fn render_resource_contents(result: &Value) -> String {
    let contents = result
        .get("contents")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let multiple = contents.len() > 1;
    let mut parts = Vec::new();
    for item in &contents {
        let uri = item.get("uri").and_then(Value::as_str).unwrap_or("");
        let mime = item
            .get("mimeType")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or("application/octet-stream");
        let body = if let Some(text) = item.get("text").and_then(Value::as_str) {
            text.to_owned()
        } else if let Some(blob) = item.get("blob").and_then(Value::as_str) {
            let bytes = blob.len() / 4 * 3;
            format!("[resource {uri}: {mime}, {bytes} bytes, blob]")
        } else {
            String::new()
        };
        if multiple {
            parts.push(format!("--- {uri}\n{body}"));
        } else {
            parts.push(body);
        }
    }
    parts.join("\n")
}

pub(super) fn render_prompt_list(server: &str, value: &Value) -> String {
    let mut out = String::new();
    for prompt in value
        .get("prompts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = prompt.get("name").and_then(Value::as_str).unwrap_or("");
        out.push_str(&format!("- [{server}] {name}"));
        if let Some(desc) = prompt
            .get("description")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            out.push_str(&format!(": {}", first_line(desc)));
        }
        let args: Vec<&str> = prompt
            .get("arguments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|a| a.get("name").and_then(Value::as_str))
            .collect();
        if !args.is_empty() {
            out.push_str(&format!(" ({})", args.join(", ")));
        }
        out.push('\n');
    }
    out
}

/// Joins prompts/get messages[].content[].text.
pub(super) fn render_prompt(result: &Value) -> String {
    let mut messages = Vec::new();
    for message in result
        .get("messages")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let mut texts = Vec::new();
        match message.get("content") {
            Some(Value::Array(blocks)) => {
                for block in blocks {
                    if let Some(text) = block.get("text").and_then(Value::as_str) {
                        texts.push(text.to_owned());
                    }
                }
            }
            Some(block) => {
                if let Some(text) = block.get("text").and_then(Value::as_str) {
                    texts.push(text.to_owned());
                }
            }
            None => {}
        }
        messages.push(texts.join("\n"));
    }
    messages.join("\n")
}

pub(super) fn render_tool_result(result: &Value) -> McpCallResult {
    let mut parts = Vec::new();
    if let Some(blocks) = result.get("content").and_then(Value::as_array) {
        for block in blocks {
            if let Some(text) = block.get("text").and_then(Value::as_str) {
                parts.push(text.to_owned());
            }
        }
    }
    let mut content = parts.join("\n");
    if content.is_empty()
        && let Some(structured) = result.get("structuredContent")
    {
        content = serde_json::to_string(structured).unwrap_or_else(|_| structured.to_string());
    }
    let is_error = result
        .get("isError")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    McpCallResult { content, is_error }
}
