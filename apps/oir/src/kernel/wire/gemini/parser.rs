use crate::kernel::llm::{StreamDelta, StreamResult, ToolCallAccum};
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::WireError;
use crate::kernel::wire::accum::Accum;
use crate::kernel::wire::json::{
    bval, parse_sse, provider_error, sown, sval, sval_opt, tool_delta,
};
use serde_json::{Value, json};

/// Stateful Gemini SSE parser.
#[derive(Debug, Default)]
pub struct GeminiParser {
    acc: Accum,
    n_calls: u64,
    finish_reason: Option<String>,
    blocked: bool,
}

impl GeminiParser {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle(&mut self, ev: &SseEvent) -> Result<Vec<StreamDelta>, WireError> {
        let mut deltas = Vec::new();
        if self.acc.is_done_marker(&ev.data) {
            return Ok(deltas);
        }
        let Some(value) = parse_sse(&ev.data) else {
            return Ok(deltas);
        };
        if let Some(err) = value.get("error").filter(|e| !e.is_null()) {
            let status = sval_opt(err, "status").unwrap_or("error");
            let message = sval_opt(err, "message").unwrap_or("gemini stream error");
            let retryable = status == "UNAVAILABLE" || status == "INTERNAL";
            return Err(provider_error(format!("{status}: {message}"), retryable));
        }
        let __g1 = sval_opt(&value, "responseId");
        let __g2 = sval_opt(&value, "modelVersion");
        self.acc.meta_first_nonempty(__g1, __g2);
        if value
            .get("promptFeedback")
            .is_some_and(|pf| !sval(pf, "blockReason").is_empty())
        {
            self.blocked = true;
            self.acc.done = true;
        }
        self.acc.usage_with(
            value.get("usageMetadata"),
            crate::kernel::wire::usage::apply_gemini,
        );
        let Some(candidates) = value.get("candidates").and_then(Value::as_array) else {
            return Ok(deltas);
        };
        for cand in candidates {
            if let Some(parts) = cand
                .get("content")
                .and_then(|c| c.get("parts"))
                .and_then(Value::as_array)
            {
                for part in parts {
                    if let Some(fc) = part.get("functionCall") {
                        self.n_calls += 1;
                        let name = sown(fc, "name");
                        let gid = sown(fc, "id");
                        let id = if gid.is_empty() {
                            format!("call_{name}_{}", self.n_calls)
                        } else {
                            gid
                        };
                        let args_val = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                        let arguments = if args_val.is_null() {
                            "{}".to_owned()
                        } else {
                            args_val.to_string()
                        };
                        let index = self.n_calls - 1;
                        self.acc.tool_calls.push(ToolCallAccum {
                            index,
                            id: id.clone(),
                            name: name.clone(),
                            arguments: arguments.clone(),
                        });
                        deltas.push(tool_delta(index, id, name, arguments));
                        continue;
                    }
                    if let Some(text_val) = part.get("text") {
                        let s = text_val.as_str().unwrap_or("");
                        if bval(part, "thought") {
                            self.acc.thinking(s, &mut deltas);
                        } else {
                            self.acc.text(s, &mut deltas);
                        }
                    }
                }
            }
            if let Some(fr) = sval_opt(cand, "finishReason").filter(|s| !s.is_empty()) {
                self.finish_reason = Some(fr.to_owned());
                self.acc.done = true;
            }
        }
        Ok(deltas)
    }

    pub fn finish(mut self) -> Result<StreamResult, WireError> {
        let fr = self.finish_reason.as_deref().unwrap_or("");
        let refused = matches!(
            fr,
            "SAFETY" | "RECITATION" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII"
        );
        let stop_reason = if self.blocked {
            Some("refusal".to_owned())
        } else if fr == "MAX_TOKENS" {
            Some("max_tokens".to_owned())
        } else if refused {
            Some("refusal".to_owned())
        } else if fr == "MALFORMED_FUNCTION_CALL" {
            return Err(WireError::new(
                "the model produced a malformed function call",
                false,
            ));
        } else if !self.acc.tool_calls.is_empty() {
            Some("tool_use".to_owned())
        } else {
            Some("end_turn".to_owned())
        };
        let text = std::mem::take(&mut self.acc.text);
        let thinking = std::mem::take(&mut self.acc.thinking);
        let tool_calls = std::mem::take(&mut self.acc.tool_calls);
        Ok(self.acc.finish_all(text, thinking, tool_calls, stop_reason))
    }
}
