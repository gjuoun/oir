use serde_json::Value;

use super::build::map_finish_reason;
use crate::kernel::llm::{StreamDelta, StreamResult, ToolCallAccum, Usage};
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::WireError;

/// Stateful completions SSE parser: delta.content / reasoning, fragmented
/// tool_calls by index, finish_reason, usage (incl. empty-choices tail).
#[derive(Debug, Default)]
pub struct CompletionsParser {
    text: String,
    thinking: String,
    tool_calls: Vec<ToolCallAccum>,
    finish_reason: Option<String>,
    usage: Usage,
    done: bool,
    overflow: bool,
    message_id: Option<String>,
    model: Option<String>,
    unparsable: usize,
}

impl CompletionsParser {
    pub fn new() -> Self {
        Self::default()
    }

    fn tool_slot(&mut self, index: u64) -> usize {
        if let Some(pos) = self.tool_calls.iter().position(|c| c.index == index) {
            return pos;
        }
        let pos = self
            .tool_calls
            .iter()
            .position(|c| c.index > index)
            .unwrap_or(self.tool_calls.len());
        self.tool_calls.insert(
            pos,
            ToolCallAccum {
                index,
                ..ToolCallAccum::default()
            },
        );
        pos
    }

    pub fn handle(&mut self, ev: &SseEvent) -> Result<Vec<StreamDelta>, WireError> {
        let mut deltas = Vec::new();
        if ev.data.trim() == "[DONE]" {
            self.done = true;
            return Ok(deltas);
        }
        let value: Value = if let Ok(v) = serde_json::from_str(&ev.data) {
            v
        } else {
            self.unparsable += 1;
            return Ok(deltas);
        };
        if self.message_id.is_none() {
            self.message_id = value.get("id").and_then(Value::as_str).map(str::to_owned);
        }
        if self.model.is_none() {
            self.model = value
                .get("model")
                .and_then(Value::as_str)
                .map(str::to_owned);
        }
        if let Some(err) = value.get("error").filter(|e| !e.is_null()) {
            let message = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("provider error")
                .to_owned();
            let etype = err.get("type").and_then(Value::as_str).unwrap_or("");
            let code = err.get("code").and_then(Value::as_str).unwrap_or("");
            let lower = message.to_ascii_lowercase();
            if lower.contains("context") && (lower.contains("length") || lower.contains("token")) {
                self.overflow = true;
            }
            let retryable = etype.contains("overload")
                || etype.contains("rate_limit")
                || code == "429"
                || code == "500"
                || code == "503"
                || message.to_ascii_lowercase().contains("overloaded");
            let mut wire = WireError::provider(message, retryable);
            wire.status = if retryable { Some(503) } else { None };
            return Err(wire);
        }
        if let Some(usage) = value.get("usage").filter(|u| u.is_object()) {
            if let Some(v) = usage.get("prompt_tokens").and_then(Value::as_u64) {
                self.usage.input_tokens = v;
            }
            if let Some(v) = usage.get("input_tokens").and_then(Value::as_u64) {
                self.usage.input_tokens = v;
            }
            if let Some(v) = usage.get("completion_tokens").and_then(Value::as_u64) {
                self.usage.output_tokens = v;
            }
            if let Some(v) = usage.get("output_tokens").and_then(Value::as_u64) {
                self.usage.output_tokens = v;
            }
        }
        let Some(choices) = value.get("choices").and_then(Value::as_array) else {
            return Ok(deltas);
        };
        for (choice_pos, choice) in choices.iter().enumerate() {
            if let Some(delta) = choice.get("delta").and_then(Value::as_object) {
                if let Some(c) = delta.get("content").and_then(Value::as_str)
                    && !c.is_empty()
                {
                    self.text.push_str(c);
                    deltas.push(StreamDelta::Text(c.to_owned()));
                }
                let reasoning = ["reasoning_content", "reasoning", "reasoning_text"]
                    .iter()
                    .find_map(|k| delta.get(*k).and_then(Value::as_str));
                if let Some(r) = reasoning
                    && !r.is_empty()
                {
                    self.thinking.push_str(r);
                    deltas.push(StreamDelta::Thinking(r.to_owned()));
                }
                if let Some(fragments) = delta.get("tool_calls").and_then(Value::as_array) {
                    for (pos, frag) in fragments.iter().enumerate() {
                        let index = frag
                            .get("index")
                            .and_then(Value::as_u64)
                            .unwrap_or(pos as u64);
                        let slot = self.tool_slot(index);
                        let mut id = String::new();
                        let mut name = String::new();
                        let mut args_delta = String::new();
                        if let Some(v) = frag
                            .get("id")
                            .and_then(Value::as_str)
                            .filter(|s| !s.is_empty())
                        {
                            self.tool_calls[slot].id = v.to_owned();
                            id = v.to_owned();
                        }
                        if let Some(func) = frag.get("function").and_then(Value::as_object) {
                            if let Some(n) = func
                                .get("name")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                self.tool_calls[slot].name = n.to_owned();
                                name = n.to_owned();
                            }
                            if let Some(a) = func.get("arguments").and_then(Value::as_str) {
                                self.tool_calls[slot].arguments.push_str(a);
                                args_delta = a.to_owned();
                            }
                        }
                        let _ = choice_pos;
                        deltas.push(StreamDelta::ToolCall {
                            index,
                            id,
                            name,
                            args_delta,
                        });
                    }
                }
            }
            if let Some(fr) = choice.get("finish_reason").and_then(Value::as_str) {
                self.finish_reason = Some(fr.to_owned());
            }
        }
        Ok(deltas)
    }

    pub fn finish(self) -> Result<StreamResult, WireError> {
        let stop_reason = self
            .finish_reason
            .as_deref()
            .map(map_finish_reason)
            .map(str::to_owned);
        Ok(StreamResult {
            text: self.text,
            thinking: self.thinking,
            tool_calls: self.tool_calls,
            stop_reason,
            usage: self.usage,
            overflow: self.overflow,
            cutoff: !self.done,
            message_id: self.message_id,
            model: self.model,
        })
    }
}
