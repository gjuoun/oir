use crate::kernel::wire::json::{bval, sval, sval_opt};
use serde_json::Value;

use super::protocol::McpCallResult;
use super::rpc::first_line;

fn block_texts(blocks: &[Value]) -> Vec<String> {
    blocks
        .iter()
        .filter_map(|b| sval_opt(b, "text").map(ToOwned::to_owned))
        .collect()
}

pub(super) fn render_prompt_list(server: &str, value: &Value) -> String {
    let mut out = String::new();
    for prompt in value
        .get("prompts")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let name = sval(prompt, "name");
        out.push_str(&format!("- [{server}] {name}"));
        if let Some(desc) = sval_opt(prompt, "description").filter(|s| !s.is_empty()) {
            out.push_str(&format!(": {}", first_line(desc)));
        }
        let __c1 = prompt.get("arguments").and_then(Value::as_array);
        let __c2 = __c1.into_iter();
        let args: Vec<&str> = __c2.flatten().filter_map(|a| sval_opt(a, "name")).collect();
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
                texts.extend(block_texts(blocks));
            }
            Some(block) => {
                if let Some(text) = sval_opt(block, "text") {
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
        parts.extend(block_texts(blocks));
    }
    let mut content = parts.join("\n");
    if content.is_empty()
        && let Some(structured) = result.get("structuredContent")
    {
        content = serde_json::to_string(structured).unwrap_or_else(|_| structured.to_string());
    }
    let is_error = bval(result, "isError");
    McpCallResult { content, is_error }
}
