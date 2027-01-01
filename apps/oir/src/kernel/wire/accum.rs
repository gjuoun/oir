//! Shared stream-accumulation state for the provider SSE parsers:
//! text/thinking appends (with their deltas), message meta, usage
//! merging, tool-call slots, [DONE] handling, and the StreamResult tail.

use serde_json::Value;

use crate::kernel::llm::{StreamDelta, StreamResult, ToolCallAccum, Usage};

#[derive(Debug, Default)]
pub(crate) struct Accum {
    pub text: String,
    pub thinking: String,
    pub tool_calls: Vec<ToolCallAccum>,
    pub usage: Usage,
    pub done: bool,
    pub overflow: bool,
    pub message_id: Option<String>,
    pub model: Option<String>,
}

impl Accum {
    /// Append visible text and emit its delta (no-op for empty input).
    pub fn text(&mut self, s: &str, out: &mut Vec<StreamDelta>) {
        if !s.is_empty() {
            self.text.push_str(s);
            out.push(StreamDelta::Text(s.to_owned()));
        }
    }

    /// Append thinking text and emit its delta (no-op for empty input).
    pub fn thinking(&mut self, s: &str, out: &mut Vec<StreamDelta>) {
        if !s.is_empty() {
            self.thinking.push_str(s);
            out.push(StreamDelta::Thinking(s.to_owned()));
        }
    }

    /// True when `data` is the [DONE] marker (which marks the stream done).
    pub fn is_done_marker(&mut self, data: &str) -> bool {
        if data.trim() == "[DONE]" {
            self.done = true;
            true
        } else {
            false
        }
    }

    /// Overwrite message id/model (Anthropic message_start semantics).
    pub fn meta_overwrite(&mut self, id: Option<&str>, model: Option<&str>) {
        self.message_id = id.map(str::to_owned);
        self.model = model.map(str::to_owned);
    }

    /// Overwrite message id/model only where a value is present.
    pub fn meta_if_some(&mut self, id: Option<&str>, model: Option<&str>) {
        if let Some(id) = id {
            self.message_id = Some(id.to_owned());
        }
        if let Some(model) = model {
            self.model = Some(model.to_owned());
        }
    }

    /// Set message id/model only where still unset (first value wins).
    pub fn meta_first(&mut self, id: Option<&str>, model: Option<&str>) {
        if self.message_id.is_none() {
            self.message_id = id.map(str::to_owned);
        }
        if self.model.is_none() {
            self.model = model.map(str::to_owned);
        }
    }

    /// Set message id/model only where still unset and non-empty.
    pub fn meta_first_nonempty(&mut self, id: Option<&str>, model: Option<&str>) {
        self.meta_first(
            id.filter(|s| !s.is_empty()),
            model.filter(|s| !s.is_empty()),
        );
    }

    /// Merge a usage payload with the provider's applier, when present.
    pub fn usage_with(&mut self, value: Option<&Value>, apply: fn(&mut Usage, &Value)) {
        if let Some(u) = value {
            apply(&mut self.usage, u);
        }
    }

    /// The slot for tool-call `index`, inserting in sorted order if new
    /// (Completions fragmented tool_calls semantics).
    pub fn tool_slot(&mut self, index: u64) -> &mut ToolCallAccum {
        if let Some(pos) = self.tool_calls.iter().position(|c| c.index == index) {
            return &mut self.tool_calls[pos];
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
        &mut self.tool_calls[pos]
    }

    /// Finish with caller-assembled text/thinking/tool_calls. Parsers
    /// that accumulated into this struct's own fields pass
    /// std::mem::take(&mut self.text) etc.; parsers with their own
    /// assembly (Anthropic blocks, Responses items) pass theirs.
    pub fn finish_all(
        self,
        text: String,
        thinking: String,
        tool_calls: Vec<ToolCallAccum>,
        stop_reason: Option<String>,
    ) -> StreamResult {
        StreamResult {
            text,
            thinking,
            tool_calls,
            stop_reason,
            usage: self.usage,
            overflow: self.overflow,
            cutoff: !self.done,
            retries: 0,
            message_id: self.message_id,
            model: self.model,
            ttft_ms: None,
            decode_ms: None,
        }
    }
}
