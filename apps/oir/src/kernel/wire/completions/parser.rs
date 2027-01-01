use crate::kernel::wire::accum::Accum;
use crate::kernel::wire::json::{parse_sse, provider_error, sval, sval_opt, tool_delta};
use serde_json::Value;

use super::build::map_finish_reason;
use crate::kernel::llm::{StreamDelta, StreamResult};
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::WireError;

/// Stateful completions SSE parser: delta.content / reasoning, fragmented
/// tool_calls by index, finish_reason, usage (incl. empty-choices tail).
#[derive(Debug, Default)]
pub struct CompletionsParser {
    acc: Accum,
    finish_reason: Option<String>,
    unparsable: usize,
}

impl CompletionsParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle(&mut self, ev: &SseEvent) -> Result<Vec<StreamDelta>, WireError> {
        let mut deltas = Vec::new();
        if self.acc.is_done_marker(&ev.data) {
            return Ok(deltas);
        }
        let Some(value) = parse_sse(&ev.data) else {
            self.unparsable += 1;
            return Ok(deltas);
        };
        self.acc
            .meta_first(sval_opt(&value, "id"), sval_opt(&value, "model"));
        if let Some(err) = value.get("error").filter(|e| !e.is_null()) {
            let __c1 = sval_opt(err, "message").unwrap_or("provider error");
            let message = __c1.to_owned();
            let etype = sval(err, "type");
            let code = sval(err, "code");
            let lower = message.to_ascii_lowercase();
            if lower.contains("context") && (lower.contains("length") || lower.contains("token")) {
                self.acc.overflow = true;
            }
            let retryable = etype.contains("overload")
                || etype.contains("rate_limit")
                || code == "429"
                || code == "500"
                || code == "503"
                || message.to_ascii_lowercase().contains("overloaded");
            return Err(provider_error(message, retryable));
        }
        self.acc.usage_with(
            value.get("usage").filter(|u| u.is_object()),
            crate::kernel::wire::usage::apply_completions,
        );
        let Some(choices) = value.get("choices").and_then(Value::as_array) else {
            return Ok(deltas);
        };
        for (choice_pos, choice) in choices.iter().enumerate() {
            if let Some(delta) = choice.get("delta").and_then(Value::as_object) {
                if let Some(c) = delta.get("content").and_then(Value::as_str) {
                    self.acc.text(c, &mut deltas);
                }
                let reasoning = ["reasoning_content", "reasoning", "reasoning_text"]
                    .iter()
                    .find_map(|k| delta.get(*k).and_then(Value::as_str));
                if let Some(r) = reasoning {
                    self.acc.thinking(r, &mut deltas);
                }
                if let Some(fragments) = delta.get("tool_calls").and_then(Value::as_array) {
                    for (pos, frag) in fragments.iter().enumerate() {
                        let index = frag
                            .get("index")
                            .and_then(Value::as_u64)
                            .unwrap_or(pos as u64);
                        let slot = self.acc.tool_slot(index);
                        let mut id = String::new();
                        let mut name = String::new();
                        let mut args_delta = String::new();
                        if let Some(v) = sval_opt(frag, "id").filter(|s| !s.is_empty()) {
                            slot.id = v.to_owned();
                            id = v.to_owned();
                        }
                        if let Some(func) = frag.get("function").and_then(Value::as_object) {
                            if let Some(n) = func
                                .get("name")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                slot.name = n.to_owned();
                                name = n.to_owned();
                            }
                            if let Some(a) = func.get("arguments").and_then(Value::as_str) {
                                slot.arguments.push_str(a);
                                args_delta = a.to_owned();
                            }
                        }
                        let _ = choice_pos;
                        deltas.push(tool_delta(index, id, name, args_delta));
                    }
                }
            }
            if let Some(fr) = sval_opt(choice, "finish_reason") {
                self.finish_reason = Some(fr.to_owned());
            }
        }
        Ok(deltas)
    }

    pub fn finish(mut self) -> Result<StreamResult, WireError> {
        let __c2 = self.finish_reason.as_deref().map(map_finish_reason);
        let stop_reason = __c2.map(str::to_owned);
        let text = std::mem::take(&mut self.acc.text);
        let thinking = std::mem::take(&mut self.acc.thinking);
        let tool_calls = std::mem::take(&mut self.acc.tool_calls);
        Ok(self.acc.finish_all(text, thinking, tool_calls, stop_reason))
    }
}
