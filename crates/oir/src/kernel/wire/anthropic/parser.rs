use super::block::Block;
use crate::kernel::llm::{StreamDelta, StreamResult, ToolCallAccum, Usage};
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::WireError;

/// Stateful Anthropic Messages SSE parser. Feed SseEvents, collect the
/// returned deltas, then call finish for the StreamResult.
#[derive(Debug, Default)]
pub struct AnthropicParser {
    text: String,
    thinking: String,
    blocks: Vec<(u64, Block)>,
    stop_reason: Option<String>,
    usage: Usage,
    message_id: Option<String>,
    model: Option<String>,
    done: bool,
    overflow: bool,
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
        if ev.data.trim() == "[DONE]" {
            self.done = true;
            return Ok(Vec::new());
        }
        // Anthropic names events via the SSE event: field; fall back to the
        // JSON type field when the name is absent.
        let mut deltas = Vec::new();
        let value: serde_json::Value = match serde_json::from_str(&ev.data) {
            Ok(v) => v,
            Err(_) => return Ok(deltas),
        };
        let event_type = ev
            .name
            .clone()
            .or_else(|| {
                value
                    .get("type")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned)
            })
            .unwrap_or_default();
        match event_type.as_str() {
            "message_start" => {
                if let Some(msg) = value.get("message") {
                    self.message_id = msg
                        .get("id")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned);
                    self.model = msg
                        .get("model")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned);
                    self.merge_usage(msg.get("usage"));
                }
            }
            "content_block_start" => {
                let index = value
                    .get("index")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                let Some(block) = value.get("content_block") else {
                    return Ok(deltas);
                };
                match block.get("type").and_then(serde_json::Value::as_str) {
                    Some("text") => {
                        let text = block
                            .get("text")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        self.block_mut(index, || Block::Text);
                        if !text.is_empty() {
                            self.text.push_str(text);
                            deltas.push(StreamDelta::Text(text.to_owned()));
                        }
                    }
                    Some("thinking") => {
                        let text = block
                            .get("thinking")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        self.block_mut(index, || Block::Thinking);
                        if !text.is_empty() {
                            self.thinking.push_str(text);
                            deltas.push(StreamDelta::Thinking(text.to_owned()));
                        }
                    }
                    Some("tool_use") => {
                        let id = block
                            .get("id")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let name = block
                            .get("name")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("")
                            .to_owned();
                        let input = block
                            .get("input")
                            .cloned()
                            .unwrap_or(serde_json::Value::Null);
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
                        deltas.push(StreamDelta::ToolCall {
                            index,
                            id,
                            name,
                            args_delta,
                        });
                    }
                    _ => {}
                }
            }
            "content_block_delta" => {
                let index = value
                    .get("index")
                    .and_then(serde_json::Value::as_u64)
                    .unwrap_or(0);
                let Some(delta) = value.get("delta") else {
                    return Ok(deltas);
                };
                match delta.get("type").and_then(serde_json::Value::as_str) {
                    Some("text_delta") => {
                        let text = delta
                            .get("text")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        if !text.is_empty() {
                            self.block_mut(index, || Block::Text);
                            self.text.push_str(text);
                            deltas.push(StreamDelta::Text(text.to_owned()));
                        }
                    }
                    Some("thinking_delta") => {
                        let text = delta
                            .get("thinking")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
                        if !text.is_empty() {
                            self.block_mut(index, || Block::Thinking);
                            self.thinking.push_str(text);
                            deltas.push(StreamDelta::Thinking(text.to_owned()));
                        }
                    }
                    Some("input_json_delta") => {
                        let frag = delta
                            .get("partial_json")
                            .and_then(serde_json::Value::as_str)
                            .unwrap_or("");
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
                            deltas.push(StreamDelta::ToolCall {
                                index,
                                id: id.clone(),
                                name: name.clone(),
                                args_delta: frag.to_owned(),
                            });
                        }
                    }
                    _ => {}
                }
            }
            "message_delta" => {
                if let Some(delta) = value.get("delta")
                    && let Some(stop) = delta.get("stop_reason").and_then(serde_json::Value::as_str)
                {
                    self.stop_reason = Some(stop.to_owned());
                }
                self.merge_usage(value.get("usage"));
            }
            "message_stop" => {
                self.done = true;
            }
            "error" => {
                let err = value.get("error");
                let etype = err
                    .and_then(|e| e.get("type"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("");
                let message = err
                    .and_then(|e| e.get("message"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("anthropic stream error")
                    .to_owned();
                if message.to_ascii_lowercase().contains("context")
                    && message.to_ascii_lowercase().contains("token")
                {
                    self.overflow = true;
                }
                let retryable = etype == "overloaded_error"
                    || etype == "rate_limit_error"
                    || etype == "api_error";
                let mut wire = WireError::provider(message, retryable);
                wire.status = if retryable { Some(503) } else { None };
                return Err(wire);
            }
            // "content_block_stop" and anything else: tool JSON is finalized
            // by accumulation; assembled arguments are taken from args_json at finish.
            _ => {}
        }
        Ok(deltas)
    }

    fn merge_usage(&mut self, usage: Option<&serde_json::Value>) {
        let Some(usage) = usage else { return };
        if let Some(v) = usage
            .get("input_tokens")
            .and_then(serde_json::Value::as_u64)
        {
            self.usage.input_tokens = v;
        }
        if let Some(v) = usage
            .get("output_tokens")
            .and_then(serde_json::Value::as_u64)
        {
            self.usage.output_tokens = v;
        }
    }

    pub fn finish(self) -> Result<StreamResult, WireError> {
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
        Ok(StreamResult {
            text: self.text,
            thinking: self.thinking,
            tool_calls,
            stop_reason: self.stop_reason,
            usage: self.usage,
            overflow: self.overflow,
            cutoff: !self.done,
            message_id: self.message_id,
            model: self.model,
        })
    }
}
