//! Parameters of one Turn (split from setup.rs for the 300-line gate).

use std::sync::Arc;

use crate::kernel::hooks::HookSpec;

use super::SteerQueue;

/// Parameters of one Turn.
#[derive(Debug, Clone)]
pub struct TurnParams {
    pub model: String,
    /// Resolved media_read per-kind model specs (config `media_read`);
    /// empty = media_read answers with the session model.
    pub media_read: std::collections::BTreeMap<String, crate::kernel::catalog::ModelSpec>,
    pub max_steps: usize,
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
}
