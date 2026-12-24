use serde_json::{Value, json};

use crate::kernel::llm::{StreamDelta, StreamResult, ToolCallAccum, Usage};
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::WireError;

#[derive(Debug, Clone, PartialEq)]
enum Block {
    Text(String),
    Thinking(String),
    ToolUse(ToolCallAccum),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum BlockKind {
    Text,
    Thinking,
}

/// Stateful Gemini SSE parser.
#[derive(Debug, Default)]
pub struct GeminiParser {
    blocks: Vec<Block>,
    open: Option<(BlockKind, String, String)>,
    n_calls: u64,
    finish_reason: Option<String>,
    blocked: bool,
    usage: Usage,
    done: bool,
    message_id: Option<String>,
    model: Option<String>,
}

impl GeminiParser {
    pub fn new() -> Self {
        Self::default()
    }

    fn close_block(&mut self) {
        if let Some((kind, text, _sig)) = self.open.take() {
            self.blocks.push(match kind {
                BlockKind::Text => Block::Text(text),
                BlockKind::Thinking => Block::Thinking(text),
            });
        }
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
        if let Some(err) = value.get("error").filter(|e| !e.is_null()) {
            let status = err.get("status").and_then(Value::as_str).unwrap_or("error");
            let message = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("gemini stream error");
            let retryable = status == "UNAVAILABLE" || status == "INTERNAL";
            let mut wire = WireError::provider(format!("{status}: {message}"), retryable);
            wire.status = if retryable { Some(503) } else { None };
            return Err(wire);
        }
        if self.message_id.is_none() {
            self.message_id = value
                .get("responseId")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if self.model.is_none() {
            self.model = value
                .get("modelVersion")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
                .map(str::to_owned);
        }
        if value
            .get("promptFeedback")
            .and_then(|pf| pf.get("blockReason"))
            .and_then(Value::as_str)
            .is_some_and(|s| !s.is_empty())
        {
            self.blocked = true;
            self.done = true;
        }
        if let Some(u) = value.get("usageMetadata") {
            self.usage.input_tokens = u
                .get("promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            self.usage.output_tokens = u
                .get("candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0)
                + u.get("thoughtsTokenCount")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
        }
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
                        self.close_block();
                        self.n_calls += 1;
                        let name = fc
                            .get("name")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let gid = fc
                            .get("id")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let id = if gid.is_empty() {
                            format!("call_{name}_{}", self.n_calls)
                        } else {
                            gid
                        };
                        let args_val = fc.get("args").cloned().unwrap_or_else(|| json!({}));
                        let arguments = if args_val.is_object() || args_val.is_array() {
                            args_val.to_string()
                        } else if args_val.is_null() {
                            "{}".to_owned()
                        } else {
                            args_val.to_string()
                        };
                        let index = self.n_calls - 1;
                        self.blocks.push(Block::ToolUse(ToolCallAccum {
                            index,
                            id: id.clone(),
                            name: name.clone(),
                            arguments: arguments.clone(),
                        }));
                        deltas.push(StreamDelta::ToolCall {
                            index,
                            id,
                            name,
                            args_delta: arguments,
                        });
                        continue;
                    }
                    if let Some(text_val) = part.get("text") {
                        let s = text_val.as_str().unwrap_or("");
                        let kind = if part
                            .get("thought")
                            .and_then(Value::as_bool)
                            .unwrap_or(false)
                        {
                            BlockKind::Thinking
                        } else {
                            BlockKind::Text
                        };
                        if self.open.as_ref().is_none_or(|(k, _, _)| *k != kind) {
                            self.close_block();
                            self.open = Some((kind, String::new(), String::new()));
                        }
                        if let Some((_, cur, cur_sig)) = &mut self.open {
                            cur.push_str(s);
                            if let Some(sig) = part
                                .get("thoughtSignature")
                                .and_then(Value::as_str)
                                .filter(|x| !x.is_empty())
                            {
                                *cur_sig = sig.to_owned();
                            }
                        }
                        if !s.is_empty() {
                            deltas.push(match kind {
                                BlockKind::Thinking => StreamDelta::Thinking(s.to_owned()),
                                BlockKind::Text => StreamDelta::Text(s.to_owned()),
                            });
                        }
                    }
                }
            }
            if let Some(fr) = cand
                .get("finishReason")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                self.finish_reason = Some(fr.to_owned());
                self.done = true;
            }
        }
        Ok(deltas)
    }

    pub fn finish(mut self) -> Result<StreamResult, WireError> {
        self.close_block();
        let mut text = String::new();
        let mut thinking = String::new();
        let mut tool_calls = Vec::new();
        for block in &self.blocks {
            match block {
                Block::Text(t) if !t.is_empty() => text.push_str(t),
                Block::Thinking(t) if !t.is_empty() => thinking.push_str(t),
                Block::ToolUse(c) => tool_calls.push(c.clone()),
                _ => {}
            }
        }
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
        } else if !tool_calls.is_empty() {
            Some("tool_use".to_owned())
        } else {
            Some("end_turn".to_owned())
        };
        Ok(StreamResult {
            text,
            thinking,
            tool_calls,
            stop_reason,
            usage: self.usage,
            overflow: false,
            cutoff: !self.done,
            message_id: self.message_id,
            model: self.model,
        })
    }
}
