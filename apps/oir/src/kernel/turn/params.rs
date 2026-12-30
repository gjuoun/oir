//! Parameters of one Turn (split from setup.rs for the 300-line gate).

use std::fmt;
use std::sync::Arc;

use serde_json::Value;

use crate::kernel::llm::{LlmError, Usage};
use crate::kernel::store::StoreError;

use crate::kernel::hooks::HookSpec;

use super::{SessionRunFactory, SteerQueue};

/// Parameters of one Turn.
#[derive(Clone)]
pub struct TurnParams {
    pub model: String,
    /// Resolved media_read per-kind model specs (config `media_read`);
    /// empty = media_read answers with the session model.
    pub media_read: std::collections::BTreeMap<String, crate::kernel::catalog::ModelSpec>,
    pub max_tokens: u32,
    /// Model context window in tokens (0 = unknown). With `max_tokens` it
    /// derives the compaction threshold (OIR-79); 0 disables compaction.
    pub context_window: i64,
    /// Lifecycle hook specs (config `hooks` key), shared with child turns.
    pub hooks: Arc<Vec<HookSpec>>,
    /// Root system prompt override (base incl. skills); None = default.
    pub system_prompt: Option<Arc<str>>,
    /// Text appended after the base in the root system prompt only (config
    /// `append_system_prompt`); worker children never see it.
    pub append_system_prompt: Option<Arc<str>>,
    /// Daemon seam: fully assembled root system prompt (shared bundle).
    /// Base/cwd/append/project sections are already rendered into it.
    pub system_prebuilt: Option<Arc<str>>,
    /// Daemon seam: pending steer messages drained at each step boundary.
    pub steer: SteerQueue,
    /// Daemon seam: resolves a subagent template's `model:` to its spec
    /// and caps-derived limits at spawn (OIR-174); None outside the daemon.
    pub model_resolver: Option<crate::kernel::catalog::ModelResolver>,
    /// Daemon seam (OIR-176): acquires the child session lease for
    /// executor-run subagent jobs; None outside the daemon.
    pub session_run: Option<SessionRunFactory>,
}

impl fmt::Debug for TurnParams {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TurnParams")
            .field("model", &self.model)
            .field("media_read", &self.media_read)
            .field("max_tokens", &self.max_tokens)
            .field("context_window", &self.context_window)
            .field("hooks", &self.hooks)
            .field("system_prompt", &self.system_prompt)
            .field("append_system_prompt", &self.append_system_prompt)
            .field("system_prebuilt", &self.system_prebuilt)
            .field("steer", &self.steer)
            .field(
                "model_resolver",
                &self.model_resolver.as_ref().map(|_| "<fn>"),
            )
            .field("session_run", &self.session_run.as_ref().map(|_| "<fn>"))
            .finish()
    }
}

/// What a finished Turn produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnOutcome {
    pub stop_reason: Option<String>,
    pub steps: usize,
    pub usage: Usage,
}

/// Observer events emitted by the turn loop (root turns only; child
/// turns run with emit_events disabled). Used for --output-format.
#[derive(Debug, Clone, PartialEq)]
pub enum TurnEvent {
    TextDelta(String),
    ToolCall {
        id: String,
        name: String,
        input: Value,
    },
    /// One codemode inner tool call (streaming-only, never stored).
    InnerToolCall {
        name: String,
        input: Value,
        is_error: bool,
    },
    ToolResult {
        id: String,
        name: String,
        content: String,
        is_error: bool,
    },
    TurnEnd {
        stop_reason: Option<String>,
        steps: usize,
        usage: Usage,
    },
}

#[derive(Debug)]
pub enum TurnError {
    Store(StoreError),
    Llm(LlmError),
    Cancelled,
}

impl fmt::Display for TurnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TurnError::Store(e) => write!(f, "store error: {e:?}"),
            TurnError::Llm(e) => write!(f, "model error: {e}"),
            TurnError::Cancelled => write!(f, "turn cancelled"),
        }
    }
}

impl std::error::Error for TurnError {}

impl From<StoreError> for TurnError {
    fn from(e: StoreError) -> Self {
        TurnError::Store(e)
    }
}

impl From<LlmError> for TurnError {
    fn from(e: LlmError) -> Self {
        if matches!(e, LlmError::Cancelled) {
            TurnError::Cancelled
        } else {
            TurnError::Llm(e)
        }
    }
}
