use std::sync::Arc;

use serde_json::Value;

/// A tool offered to the model.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolDef {
    pub name: String,
    pub description: String,
    pub input_schema: Value,
}

impl ToolDef {
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
    ) -> Self {
        Self {
            name: name.into(),
            description: description.into(),
            input_schema,
        }
    }
}

/// Canonical request. messages is an Anthropic-shaped JSON array:
/// objects with role and content (string, or array of content blocks with
/// type text / tool_use / tool_result / thinking). Adapters convert it
/// to their own wire shape.
#[derive(Debug, Clone, PartialEq)]
pub struct Request {
    pub model: String,
    pub system: Option<Arc<str>>,
    pub messages: Value,
    pub tools: Arc<Vec<ToolDef>>,
    pub max_tokens: u32,
}

impl Request {
    /// One user text message, no tools.
    pub fn text(model: impl Into<String>, prompt: impl Into<String>) -> Self {
        let prompt = prompt.into();
        Self {
            model: model.into(),
            system: None,
            messages: serde_json::json!([
                {"role": "user", "content": [{"type": "text", "text": prompt}]}
            ]),
            tools: Arc::default(),
            max_tokens: 1024,
        }
    }
}

/// Token usage. `input_tokens` excludes cache tokens; cache reads and
/// writes are reported separately (normalized across all four wires).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Usage {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

impl Usage {
    pub fn total_tokens(&self) -> u64 {
        self.input_tokens + self.output_tokens
    }

    pub fn is_zero(&self) -> bool {
        self.input_tokens == 0
            && self.output_tokens == 0
            && self.cache_read_tokens == 0
            && self.cache_write_tokens == 0
    }
}

impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, rhs: Usage) {
        self.input_tokens += rhs.input_tokens;
        self.output_tokens += rhs.output_tokens;
        self.cache_read_tokens += rhs.cache_read_tokens;
        self.cache_write_tokens += rhs.cache_write_tokens;
    }
}

/// One streamed delta forwarded to the caller callback.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamDelta {
    Text(String),
    Thinking(String),
    ToolCall {
        index: u64,
        id: String,
        name: String,
        args_delta: String,
    },
    Done {
        stop_reason: Option<String>,
        usage: Usage,
    },
}

/// One reassembled tool call in a StreamResult.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolCallAccum {
    pub index: u64,
    pub id: String,
    pub name: String,
    pub arguments: String,
}

impl ToolCallAccum {
    pub fn args(&self) -> Option<Value> {
        serde_json::from_str(&self.arguments).ok()
    }
}

/// Final result of a completed stream.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamResult {
    pub text: String,
    pub thinking: String,
    pub tool_calls: Vec<ToolCallAccum>,
    pub stop_reason: Option<String>,
    pub usage: Usage,
    /// Provider reported a context-window overflow.
    pub overflow: bool,
    /// Stream ended without a terminal done marker (message_stop / [DONE]).
    pub cutoff: bool,
    /// Number of retried attempts before this result succeeded.
    pub retries: u32,
    pub message_id: Option<String>,
    pub model: Option<String>,
    /// Request sent -> first content/thinking delta (ms); set by the supervisor.
    pub ttft_ms: Option<u64>,
    /// First content/thinking delta -> stream done (ms); set by the supervisor.
    pub decode_ms: Option<u64>,
}
