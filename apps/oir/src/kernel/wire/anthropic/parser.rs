use super::block::Block;
use crate::kernel::llm::{StreamDelta, StreamResult, ToolCallAccum};
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::WireError;
use crate::kernel::wire::accum::Accum;
use crate::kernel::wire::json::{
    nval, parse_sse, provider_error, sown, sval, sval_opt, tool_delta,
};

/// Stateful Anthropic Messages SSE parser. Feed SseEvents, collect the
/// returned deltas, then call finish for the StreamResult.
#[derive(Debug, Default)]
pub struct AnthropicParser {
    acc: Accum,
    blocks: Vec<(u64, Block)>,
    stop_reason: Option<String>,
}

impl AnthropicParser {
    pub fn new() -> Self {
        Self::default()
    }

    fn block_mut(&mut self, index: u64, make: impl FnOnce() -> Block) -> &mut Block {
        if let Some(pos) = self.blocks.iter().position(|(i, _)| *i == index) {
            return &mut self.blocks[pos].1;
        }
        self.blocks.push((index, make()));
        let last = self.blocks.len() - 1;
        &mut self.blocks[last].1
    }

    pub fn handle(&mut self, ev: &SseEvent) -> Result<Vec<StreamDelta>, WireError> {
        if self.acc.is_done_marker(&ev.data) {
            return Ok(Vec::new());
        }
        // Anthropic names events via the SSE event: field; fall back to the
        // JSON type field when the name is absent.
        let mut deltas = Vec::new();
        let Some(value) = parse_sse(&ev.data) else {
            return Ok(deltas);
        };
        let __c1 = ev.name.clone();
        let __c2 = __c1.or_else(|| sval_opt(&value, "type").map(str::to_owned));
        let event_type = __c2.unwrap_or_default();
        match event_type.as_str() {
            "message_start" => {
                if let Some(msg) = value.get("message") {
                    self.acc
                        .meta_overwrite(sval_opt(msg, "id"), sval_opt(msg, "model"));
                    self.acc.usage_with(
                        msg.get("usage"),
                        crate::kernel::wire::usage::apply_anthropic,
                    );
                }
            }
            "content_block_start" => {
                let index = nval(&value, "index");
                let Some(block) = value.get("content_block") else {
                    return Ok(deltas);
                };
                match sval_opt(block, "type") {
                    Some("text") => {
                        let text = sval(block, "text");
                        self.block_mut(index, || Block::Text);
                        self.acc.text(text, &mut deltas);
                    }
                    Some("thinking") => {
                        let text = sval(block, "thinking");
                        self.block_mut(index, || Block::Thinking);
                        self.acc.thinking(text, &mut deltas);
                    }
                    Some("tool_use") => {
                        let id = sown(block, "id");
                        let name = sown(block, "name");
                        let __c4 = block.get("input").cloned();
                        let input = __c4.unwrap_or(serde_json::Value::Null);
                        let args_delta = if input.is_null() || input == serde_json::json!({}) {
                            String::new()
                        } else {
                            input.to_string()
                        };
                        self.block_mut(index, || Block::ToolUse {
                            id: id.clone(),
                            name: name.clone(),
                            args_json: args_delta.clone(),
                            input: input.clone(),
                        });
                        deltas.push(tool_delta(index, id, name, args_delta));
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let index = nval(&value, "index");
                let Some(delta) = value.get("delta") else {
                    return Ok(deltas);
                };
                match sval_opt(delta, "type") {
                    Some("text_delta") => {
                        let text = sval(delta, "text");
                        if !text.is_empty() {
                            self.block_mut(index, || Block::Text);
                        }
                        self.acc.text(text, &mut deltas);
                    }
                    Some("thinking_delta") => {
                        let text = sval(delta, "thinking");
                        if !text.is_empty() {
                            self.block_mut(index, || Block::Thinking);
                        }
                        self.acc.thinking(text, &mut deltas);
                    }
                    Some("input_json_delta") => {
                        let frag = sval(delta, "partial_json");
                        let block = self.block_mut(index, || Block::ToolUse {
                            id: String::new(),
                            name: String::new(),
                            args_json: String::new(),
                            input: serde_json::Value::Null,
                        });
                        if let Block::ToolUse {
                            id,
                            name,
                            args_json,
                            ..
                        } = block
                        {
                            args_json.push_str(frag);
                            deltas.push(tool_delta(
                                index,
                                id.clone(),
                                name.clone(),
                                frag.to_owned(),
                            ));
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(delta) = value.get("delta")
                    && let Some(stop) = sval_opt(delta, "stop_reason")
                {
                    self.stop_reason = Some(stop.to_owned());
                }
                self.acc.usage_with(
                    value.get("usage"),
                    crate::kernel::wire::usage::apply_anthropic,
                );
            }
            "message_stop" => {
                self.acc.done = true;
            }
            "error" => {
                let err = value.get("error");
                let etype = err.map_or("", |e| sval(e, "type"));
                let __c1 = err.and_then(|e| sval_opt(e, "message"));
                let message = __c1.unwrap_or("anthropic stream error").to_owned();
                if message.to_ascii_lowercase().contains("context")
                    && message.to_ascii_lowercase().contains("token")
                {
                    self.acc.overflow = true;
                }
                let retryable = etype == "overloaded_error"
                    || etype == "rate_limit_error"
                    || etype == "api_error";
                return Err(provider_error(message, retryable));
            }
            // "content_block_stop" and anything else: tool JSON is finalized
            // by accumulation; assembled arguments are taken from args_json at finish.
            _ => {}
        }
        Ok(deltas)
    }

    pub fn finish(mut self) -> Result<StreamResult, WireError> {
        let mut tool_calls = Vec::new();
        for (index, block) in &self.blocks {
            if let Block::ToolUse {
                id,
                name,
                args_json,
                input,
            } = block
            {
                let arguments = if !args_json.is_empty() {
                    args_json.clone()
                } else if input.is_null() {
                    String::new()
                } else {
                    input.to_string()
                };
                tool_calls.push(ToolCallAccum {
                    index: *index,
                    id: id.clone(),
                    name: name.clone(),
                    arguments,
                });
            }
        }
        tool_calls.sort_by_key(|c| c.index);
        let text = std::mem::take(&mut self.acc.text);
        let thinking = std::mem::take(&mut self.acc.thinking);
        Ok(self
            .acc
            .finish_all(text, thinking, tool_calls, self.stop_reason))
    }
}
