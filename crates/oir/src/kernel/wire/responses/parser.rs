use serde_json::Value;

use super::{Item, ResponsesParser};
use crate::kernel::llm::{StreamDelta, StreamResult, ToolCallAccum};
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::WireError;

impl ResponsesParser {
    pub fn new() -> Self {
        Self::default()
    }

    fn item(&mut self, idx: u64) -> &mut Item {
        self.items.entry(idx).or_default()
    }

    pub fn handle(&mut self, ev: &SseEvent) -> Result<Vec<StreamDelta>, WireError> {
        let mut deltas = Vec::new();
        if ev.data.trim() == "[DONE]" {
            self.done = true;
            return Ok(deltas);
        }
        let value: Value = match serde_json::from_str(&ev.data) {
            Ok(v) => v,
            Err(_) => return Ok(deltas),
        };
        let event_type = value
            .get("type")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .or_else(|| ev.name.clone())
            .unwrap_or_default();
        let idx = value
            .get("output_index")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        match event_type.as_str() {
            "response.created" | "response.in_progress" => {
                if let Some(r) = value.get("response") {
                    if let Some(id) = r.get("id").and_then(Value::as_str) {
                        self.message_id = Some(id.to_owned());
                    }
                    if let Some(m) = r.get("model").and_then(Value::as_str) {
                        self.model = Some(m.to_owned());
                    }
                }
            }
            "response.output_item.added" => {
                let (kind, call_id, name) = {
                    let item_obj = value.get("item");
                    let get = |k: &str| {
                        item_obj
                            .and_then(|i| i.get(k))
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned()
                    };
                    (get("type"), get("call_id"), get("name"))
                };
                let it = self.item(idx);
                if !kind.is_empty() {
                    it.kind = kind.clone();
                }
                if !call_id.is_empty() {
                    it.call_id = call_id.clone();
                }
                if !name.is_empty() {
                    it.name = name.clone();
                }
                if kind == "function_call" {
                    deltas.push(StreamDelta::ToolCall {
                        index: idx,
                        id: call_id,
                        name,
                        args_delta: String::new(),
                    });
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                let s = value.get("delta").and_then(Value::as_str).unwrap_or("");
                if !s.is_empty() {
                    let it = self.item(idx);
                    if it.kind.is_empty() {
                        it.kind = "reasoning".to_owned();
                    }
                    it.text.push_str(s);
                    deltas.push(StreamDelta::Thinking(s.to_owned()));
                }
            }
            "response.output_text.delta" => {
                let s = value.get("delta").and_then(Value::as_str).unwrap_or("");
                if !s.is_empty() {
                    let it = self.item(idx);
                    if it.kind.is_empty() {
                        it.kind = "message".to_owned();
                    }
                    it.text.push_str(s);
                    deltas.push(StreamDelta::Text(s.to_owned()));
                }
            }
            "response.refusal.delta" => {
                let s = value.get("delta").and_then(Value::as_str).unwrap_or("");
                self.refusal = true;
                if !s.is_empty() {
                    let it = self.item(idx);
                    if it.kind.is_empty() {
                        it.kind = "message".to_owned();
                    }
                    it.text.push_str(s);
                    deltas.push(StreamDelta::Text(s.to_owned()));
                }
            }
            "response.function_call_arguments.delta" => {
                let s = value.get("delta").and_then(Value::as_str).unwrap_or("");
                let it = self.item(idx);
                if it.kind.is_empty() {
                    it.kind = "function_call".to_owned();
                }
                it.args.push_str(s);
                let (id, name) = (it.call_id.clone(), it.name.clone());
                deltas.push(StreamDelta::ToolCall {
                    index: idx,
                    id,
                    name,
                    args_delta: s.to_owned(),
                });
            }
            "response.output_item.done" => {
                if let Some(item_obj) = value.get("item").cloned() {
                    let kind = item_obj
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let call_id = item_obj
                        .get("call_id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let name = item_obj
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let arguments = item_obj
                        .get("arguments")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let fallback_text =
                        item_obj
                            .get("content")
                            .and_then(Value::as_array)
                            .map(|parts| {
                                let mut t = String::new();
                                for p in parts {
                                    if let Some(x) = p.get("text").and_then(Value::as_str) {
                                        t.push_str(x);
                                    }
                                    if let Some(x) = p.get("refusal").and_then(Value::as_str) {
                                        t.push_str(x);
                                    }
                                }
                                t
                            });
                    let it = self.item(idx);
                    if it.kind.is_empty() {
                        it.kind = kind;
                    }
                    if !call_id.is_empty() {
                        it.call_id = call_id;
                    }
                    if !name.is_empty() {
                        it.name = name;
                    }
                    if arguments.is_some() {
                        it.fallback_args = arguments;
                    }
                    if fallback_text.is_some() {
                        it.fallback_text = fallback_text;
                    }
                }
            }
            "response.completed" | "response.incomplete" | "response.done" => {
                self.done = true;
                if let Some(r) = value.get("response") {
                    self.status = r.get("status").and_then(Value::as_str).map(str::to_owned);
                    self.reason = r
                        .get("incomplete_details")
                        .and_then(|d| d.get("reason"))
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    if let Some(u) = r.get("usage") {
                        if let Some(v) = u.get("input_tokens").and_then(Value::as_u64) {
                            self.usage.input_tokens = v;
                        }
                        if let Some(v) = u.get("output_tokens").and_then(Value::as_u64) {
                            self.usage.output_tokens = v;
                        }
                    }
                }
                if self.status.is_none() {
                    self.status = Some(if event_type == "response.incomplete" {
                        "incomplete".to_owned()
                    } else {
                        "completed".to_owned()
                    });
                }
            }
            "response.failed" => {
                let err = value.get("response").and_then(|r| r.get("error"));
                let message = err
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .unwrap_or("unknown error")
                    .to_owned();
                let code = err
                    .and_then(|e| e.get("code"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let retryable = code == "server_error";
                let mut wire =
                    WireError::provider(format!("response failed: {message}"), retryable);
                wire.status = if retryable { Some(503) } else { None };
                return Err(wire);
            }
            "error" => {
                let message = value
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("error");
                let code = value.get("code").and_then(Value::as_str).unwrap_or("error");
                let retryable = code == "server_error";
                let mut wire = WireError::provider(format!("{code}: {message}"), retryable);
                wire.status = if retryable { Some(503) } else { None };
                return Err(wire);
            }
            _ => {}
        }
        Ok(deltas)
    }

    pub fn finish(self) -> Result<StreamResult, WireError> {
        let mut text = String::new();
        let mut thinking = String::new();
        let mut tool_calls = Vec::new();
        for (index, item) in &self.items {
            let item_text = if item.text.is_empty() {
                item.fallback_text.clone().unwrap_or_default()
            } else {
                item.text.clone()
            };
            if item.kind == "reasoning" {
                thinking.push_str(&item_text);
            } else {
                text.push_str(&item_text);
            }
            if item.kind == "function_call" {
                let arguments = match &item.fallback_args {
                    Some(a) if !a.is_empty() => a.clone(),
                    _ => item.args.clone(),
                };
                tool_calls.push(ToolCallAccum {
                    index: *index,
                    id: item.call_id.clone(),
                    name: item.name.clone(),
                    arguments,
                });
            }
        }
        let incomplete = self.status.as_deref() == Some("incomplete");
        let stop_reason = if self.refusal {
            "refusal".to_owned()
        } else if !tool_calls.is_empty() {
            "tool_use".to_owned()
        } else if incomplete && self.reason.as_deref() == Some("max_output_tokens") {
            "max_tokens".to_owned()
        } else if incomplete && self.reason.as_deref() == Some("content_filter") {
            "refusal".to_owned()
        } else {
            "end_turn".to_owned()
        };
        Ok(StreamResult {
            text,
            thinking,
            tool_calls,
            stop_reason: Some(stop_reason),
            usage: self.usage,
            overflow: false,
            cutoff: !self.done,
            message_id: self.message_id,
            model: self.model,
        })
    }
}
