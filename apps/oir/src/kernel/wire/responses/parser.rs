use crate::kernel::wire::json::{
    nval, parse_sse, provider_error, sown, sval, sval_opt, tool_delta,
};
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

    /// Append one text/thinking delta to an item (defaulting its kind)
    /// and emit the matching stream delta; empty input is a no-op.
    fn item_text(
        &mut self,
        idx: u64,
        kind: &str,
        s: &str,
        thinking: bool,
        deltas: &mut Vec<StreamDelta>,
    ) {
        if s.is_empty() {
            return;
        }
        let it = self.item(idx);
        if it.kind.is_empty() {
            it.kind = kind.to_owned();
        }
        it.text.push_str(s);
        deltas.push(if thinking {
            StreamDelta::Thinking(s.to_owned())
        } else {
            StreamDelta::Text(s.to_owned())
        });
    }

    pub fn handle(&mut self, ev: &SseEvent) -> Result<Vec<StreamDelta>, WireError> {
        let mut deltas = Vec::new();
        if self.acc.is_done_marker(&ev.data) {
            return Ok(deltas);
        }
        let Some(value) = parse_sse(&ev.data) else {
            return Ok(deltas);
        };
        let __c1 = sval_opt(&value, "type");
        let __c2 = __c1.filter(|s| !s.is_empty()).map(str::to_owned);
        let event_type = __c2.or_else(|| ev.name.clone()).unwrap_or_default();
        let idx = nval(&value, "output_index");
        match event_type.as_str() {
            "response.created" | "response.in_progress" => {
                if let Some(r) = value.get("response") {
                    self.acc
                        .meta_if_some(sval_opt(r, "id"), sval_opt(r, "model"));
                }
            }
            "response.output_item.added" => {
                let (kind, call_id, name) = {
                    let item_obj = value.get("item");
                    let get = |k: &str| item_obj.map_or_else(String::new, |i| sown(i, k));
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
                    deltas.push(tool_delta(idx, call_id, name, String::new()));
                }
            }
            "response.reasoning_summary_text.delta" | "response.reasoning_text.delta" => {
                let s = sval(&value, "delta");
                self.item_text(idx, "reasoning", s, true, &mut deltas);
            }
            "response.output_text.delta" => {
                let s = sval(&value, "delta");
                self.item_text(idx, "message", s, false, &mut deltas);
            }
            "response.refusal.delta" => {
                let s = sval(&value, "delta");
                self.refusal = true;
                self.item_text(idx, "message", s, false, &mut deltas);
            }
            "response.function_call_arguments.delta" => {
                let s = sval(&value, "delta");
                let it = self.item(idx);
                if it.kind.is_empty() {
                    it.kind = "function_call".to_owned();
                }
                it.args.push_str(s);
                let (id, name) = (it.call_id.clone(), it.name.clone());
                deltas.push(tool_delta(idx, id, name, s.to_owned()));
            }
            "response.output_item.done" => {
                if let Some(item_obj) = value.get("item").cloned() {
                    let kind = sown(&item_obj, "type");
                    let call_id = sown(&item_obj, "call_id");
                    let name = sown(&item_obj, "name");
                    let arguments = sval_opt(&item_obj, "arguments").map(str::to_owned);
                    let fallback_text =
                        item_obj
                            .get("content")
                            .and_then(Value::as_array)
                            .map(|parts| {
                                let mut t = String::new();
                                for p in parts {
                                    if let Some(x) = sval_opt(p, "text") {
                                        t.push_str(x);
                                    }
                                    if let Some(x) = sval_opt(p, "refusal") {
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
                self.acc.done = true;
                if let Some(r) = value.get("response") {
                    self.status = sval_opt(r, "status").map(str::to_owned);
                    let __c1 = r.get("incomplete_details").and_then(|d| d.get("reason"));
                    self.reason = __c1.and_then(Value::as_str).map(str::to_owned);
                    self.acc
                        .usage_with(r.get("usage"), crate::kernel::wire::usage::apply_responses);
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
                let __c2 = err.and_then(|e| e.get("message")).and_then(Value::as_str);
                let message = __c2.unwrap_or("unknown error").to_owned();
                let __c3 = err.and_then(|e| e.get("code"));
                let code = __c3.and_then(Value::as_str).unwrap_or("");
                let retryable = code == "server_error";
                return Err(provider_error(
                    format!("response failed: {message}"),
                    retryable,
                ));
            }
            "error" => {
                let message = sval_opt(&value, "message").unwrap_or("error");
                let code = sval_opt(&value, "code").unwrap_or("error");
                let retryable = code == "server_error";
                return Err(provider_error(format!("{code}: {message}"), retryable));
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
        Ok(self
            .acc
            .finish_all(text, thinking, tool_calls, Some(stop_reason)))
    }
}
