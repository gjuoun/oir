//! JSON-lines protocol between the oir CLI client and its local daemon.

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::cost::CostBreakdown;
use crate::kernel::llm::Usage;
use crate::kernel::turn::TurnEvent;

/// Binary/daemon version checked on every request.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Prompt parts sent by the client (attachments already resolved).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunPrompt {
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub base: String,
    #[serde(default)]
    pub image_count: u32,
}

/// CLI flag overrides applied inside the daemon.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunOverrides {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub session: Option<String>,
    #[serde(default)]
    pub continue_last: bool,
    #[serde(default)]
    pub mode: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
    #[serde(default)]
    pub fast: bool,
    #[serde(default)]
    pub no_save: bool,
    #[serde(default)]
    pub output_format: Option<String>,
}

impl RunOverrides {
    /// Captures CLI overrides into the wire shape.
    pub fn from_cli(o: &crate::kernel::config::CliOverrides) -> Self {
        RunOverrides {
            model: o.model.clone(),
            session: o.session.clone(),
            continue_last: o.continue_last,
            mode: o.mode.map(|m| m.as_str().to_owned()),
            effort: o.effort.clone(),
            fast: o.fast,
            no_save: o.no_save,
            output_format: o.output_format.clone(),
        }
    }

    /// Restores CLI overrides from the wire shape.
    pub fn to_cli(&self) -> crate::kernel::config::CliOverrides {
        crate::kernel::config::CliOverrides {
            model: self.model.clone(),
            session: self.session.clone(),
            continue_last: self.continue_last,
            mode: self
                .mode
                .as_deref()
                .and_then(crate::kernel::types::PermissionMode::parse),
            effort: self.effort.clone(),
            fast: self.fast,
            no_save: self.no_save,
            output_format: self.output_format.clone(),
        }
    }
}

/// One client request line.
// Run carries the full prompt/overrides/env payload; Shutdown is a unit
// variant on the same wire enum, so the size gap is intentional.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    Run {
        version: String,
        cwd: String,
        overrides: RunOverrides,
        prompt: RunPrompt,
        #[serde(default)]
        env: BTreeMap<String, String>,
    },
    /// Graceful stop: the daemon flushes every store, acks, and exits.
    Shutdown,
}

/// Result metadata as serialized in result lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageLine {
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_write_tokens: u64,
}

impl From<&Usage> for UsageLine {
    fn from(u: &Usage) -> Self {
        UsageLine {
            input_tokens: u.input_tokens,
            output_tokens: u.output_tokens,
            cache_read_tokens: u.cache_read_tokens,
            cache_write_tokens: u.cache_write_tokens,
        }
    }
}

/// Cost breakdown as serialized in result lines (camelCase keys).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CostLine {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
    pub total: f64,
}

impl From<&CostBreakdown> for CostLine {
    fn from(c: &CostBreakdown) -> Self {
        CostLine {
            input: c.input,
            output: c.output,
            cache_read: c.cache_read,
            cache_write: c.cache_write,
            total: c.total,
        }
    }
}

/// Error kinds carried by error lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Config,
    Runtime,
    VersionMismatch,
}

/// One daemon response line.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Line {
    TextDelta {
        session_id: String,
        text: String,
    },
    ToolCall {
        session_id: String,
        id: String,
        name: String,
        input: Value,
    },
    ToolResult {
        session_id: String,
        id: String,
        name: String,
        content: String,
        is_error: bool,
    },
    TurnEnd {
        session_id: String,
        stop_reason: Option<String>,
        steps: usize,
        usage: UsageLine,
    },
    Result {
        session_id: String,
        model: String,
        model_name: String,
        stop_reason: Option<String>,
        is_error: bool,
        error: Option<String>,
        result: String,
        steps: usize,
        usage: UsageLine,
        cost: CostLine,
    },
    Warning {
        message: String,
    },
    Error {
        kind: ErrorKind,
        message: String,
    },
    Shutdown,
}

impl Line {
    /// Converts a kernel turn event into its canonical stream line.
    pub fn from_event(session_id: &str, event: &TurnEvent) -> Line {
        match event {
            TurnEvent::TextDelta(text) => Line::TextDelta {
                session_id: session_id.to_owned(),
                text: text.clone(),
            },
            TurnEvent::ToolCall { id, name, input } => Line::ToolCall {
                session_id: session_id.to_owned(),
                id: id.clone(),
                name: name.clone(),
                input: input.clone(),
            },
            TurnEvent::ToolResult {
                id,
                name,
                content,
                is_error,
            } => Line::ToolResult {
                session_id: session_id.to_owned(),
                id: id.clone(),
                name: name.clone(),
                content: content.clone(),
                is_error: *is_error,
            },
            TurnEvent::TurnEnd {
                stop_reason,
                steps,
                usage,
            } => Line::TurnEnd {
                session_id: session_id.to_owned(),
                stop_reason: stop_reason.clone(),
                steps: *steps,
                usage: UsageLine::from(usage),
            },
        }
    }
}

/// Protocol encode/decode failure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProtoError(pub String);

impl fmt::Display for ProtoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ProtoError {}

pub fn encode_request(req: &Request) -> Result<String, ProtoError> {
    serde_json::to_string(req).map_err(|e| ProtoError(e.to_string()))
}

pub fn decode_request(line: &str) -> Result<Request, ProtoError> {
    serde_json::from_str(line).map_err(|e| ProtoError(e.to_string()))
}

pub fn encode_line(line: &Line) -> Result<String, ProtoError> {
    serde_json::to_string(line).map_err(|e| ProtoError(e.to_string()))
}

pub fn decode_line(line: &str) -> Result<Line, ProtoError> {
    serde_json::from_str(line).map_err(|e| ProtoError(e.to_string()))
}

#[cfg(test)]
#[path = "tests/proto.rs"]
mod tests;
