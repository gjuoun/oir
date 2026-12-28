//! ACP `session/update` → daemon `Line` translation for host mode (OIR-159).
//!
//! The host turn loop forwards every ACP update through `HostTurn`, which
//! tracks usage and the streamed assistant text and yields the Lines the
//! existing CLI renderers already understand. The translator is the only
//! place that knows ACP shapes; `proto::Line` stays ACP-free.

use std::collections::HashMap;

use serde_json::{Value, json};

use super::proto::{CostLine, Line, UsageLine};
use crate::kernel::stats::SessionStats;

/// One host turn's translation state (usage, streamed text, tool titles).
#[derive(Default)]
#[allow(dead_code)] // used by the host turn loop (OIR-160)
pub(crate) struct HostTurn {
    text: String,
    steps: usize,
    input_tokens: u64,
    output_tokens: u64,
    cache_read_tokens: u64,
    cache_write_tokens: u64,
    tool_names: HashMap<String, String>,
    tool_uses: Vec<Value>,
    tool_results: Vec<(String, String, String, bool)>,
}

#[allow(dead_code)] // used by the host turn loop (OIR-160)
impl HostTurn {
    /// Translates one ACP `session/update` notification frame
    /// (`{method, params:{sessionId, update}}`) into lines to render;
    /// the inner update object is accepted too.
    pub(crate) fn update(&mut self, session_id: &str, frame: &Value) -> Vec<Line> {
        let update = frame
            .get("params")
            .and_then(|params| params.get("update"))
            .unwrap_or(frame);
        let kind = update
            .get("sessionUpdate")
            .and_then(Value::as_str)
            .unwrap_or("");
        match kind {
            "agent_message_chunk" => {
                let text = content_text(update.get("content"));
                if text.is_empty() {
                    return Vec::new();
                }
                self.text.push_str(&text);
                vec![Line::TextDelta {
                    session_id: session_id.to_owned(),
                    text,
                }]
            }
            // Thinking (agent_thought_chunk) is dropped from the stream
            // (kept in the transcript); unknown kinds are ignored too.
            "tool_call" => {
                let id = update
                    .get("toolCallId")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned();
                let name = update
                    .get("title")
                    .and_then(Value::as_str)
                    .or_else(|| update.get("kind").and_then(Value::as_str))
                    .unwrap_or("tool")
                    .to_owned();
                self.steps += 1;
                self.tool_names.insert(id.clone(), name.clone());
                let input = update
                    .get("rawInput")
                    .cloned()
                    .unwrap_or_else(|| update.clone());
                self.tool_uses.push(json!({
                    "type": "tool_use",
                    "id": id,
                    "name": name,
                    "input": input.clone(),
                }));
                vec![Line::ToolCall {
                    session_id: session_id.to_owned(),
                    id,
                    name,
                    input,
                }]
            }
            "tool_call_update" => self.tool_update(session_id, update),
            "usage_update" => {
                if let Some(usage) = update.get("usage") {
                    self.add_usage(usage);
                }
                Vec::new()
            }
            _ => Vec::new(),
        }
    }

    fn tool_update(&mut self, session_id: &str, update: &Value) -> Vec<Line> {
        let id = update
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_owned();
        let name = self
            .tool_names
            .get(&id)
            .cloned()
            .unwrap_or_else(|| "tool".to_owned());
        let status = update.get("status").and_then(Value::as_str).unwrap_or("");
        if status == "completed" || status == "failed" {
            let content = content_text(update.get("content"));
            let is_error = status == "failed";
            self.tool_results
                .push((id.clone(), name.clone(), content.clone(), is_error));
            vec![Line::ToolResult {
                session_id: session_id.to_owned(),
                id,
                name,
                content,
                is_error,
            }]
        } else {
            vec![Line::InnerToolCall {
                session_id: session_id.to_owned(),
                name,
                input: update.clone(),
                is_error: false,
            }]
        }
    }

    /// Adds an ACP usage object ({inputTokens, outputTokens, ...}).
    pub(crate) fn add_usage(&mut self, usage: &Value) {
        self.input_tokens += usage
            .get("inputTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        self.output_tokens += usage
            .get("outputTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        self.cache_read_tokens += usage
            .get("cacheReadTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        self.cache_write_tokens += usage
            .get("cacheWriteTokens")
            .and_then(Value::as_u64)
            .unwrap_or(0);
    }

    /// The streamed assistant text so far.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// tool_use blocks seen this round (store assistant payload).
    pub(crate) fn tool_uses(&self) -> &[Value] {
        &self.tool_uses
    }

    /// Finished tool calls: (toolCallId, name, content, is_error).
    pub(crate) fn tool_results(&self) -> &[(String, String, String, bool)] {
        &self.tool_results
    }

    /// Accumulated usage (including the prompt response's usage, if any).
    pub(crate) fn usage_line(&self) -> UsageLine {
        UsageLine {
            input_tokens: self.input_tokens,
            output_tokens: self.output_tokens,
            cache_read_tokens: self.cache_read_tokens,
            cache_write_tokens: self.cache_write_tokens,
        }
    }

    /// Final `Line::Result` for a settled prompt response.
    pub(crate) fn result_line(
        &mut self,
        session_id: &str,
        model: &str,
        model_name: &str,
        response: &Value,
    ) -> Line {
        if let Some(usage) = response.get("usage") {
            self.add_usage(usage);
        }
        let stop_reason = response
            .get("stopReason")
            .and_then(Value::as_str)
            .map(str::to_owned);
        let is_error = stop_reason.as_deref() == Some("error");
        Line::Result {
            session_id: session_id.to_owned(),
            model: model.to_owned(),
            model_name: model_name.to_owned(),
            stop_reason,
            is_error,
            error: None,
            result: self.text.clone(),
            report_path: String::new(),
            steps: self.steps,
            stats: SessionStats::default(),
            usage: self.usage_line(),
            cost: CostLine::default(),
        }
    }
}

/// Text of an ACP content value: a text block, or a list of blocks
/// (string content, {type:"text",text}, or {type:"content",content:{...}}).
fn content_text(content: Option<&Value>) -> String {
    let Some(content) = content else {
        return String::new();
    };
    match content {
        Value::String(text) => text.clone(),
        Value::Object(map) => {
            if let Some(text) = map.get("text").and_then(Value::as_str) {
                return text.to_owned();
            }
            map.get("content")
                .map_or_else(String::new, |inner| content_text(Some(inner)))
        }
        Value::Array(items) => {
            let mut out = String::new();
            for item in items {
                let part = content_text(Some(item));
                if part.is_empty() {
                    continue;
                }
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&part);
            }
            out
        }
        _ => String::new(),
    }
}

#[cfg(test)]
#[path = "tests/host_update.rs"]
mod tests;
