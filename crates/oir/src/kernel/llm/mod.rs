//! LLM supervisor: request to streamed deltas to result (owner: OIR-14 / M1-T3).
//!
//! Callback contract: stream() takes an FnMut(StreamDelta) callback that
//! runs on the task driving stream(); the kernel should forward deltas
//! into its mpsc channel from that callback (answers Q1). The supervisor
//! resolves the model via catalog, reads the credential via secrets
//! (spawn_blocking), dispatches on WireApi, drives transport, forwards
//! parser deltas, emits a final Done delta, and retries at most 8 times
//! on retryable errors only before any output delta.
//!
//! Rerun the live magpie test with:
//! cargo test -p oir live_magpie_stream -- --ignored --nocapture

use std::time::Duration;

use crate::kernel::catalog::{CatalogError, ModelSpec};
use crate::kernel::config::PromptCache;
use crate::kernel::secrets::SecretError;
use crate::kernel::transport::TransportError;
use crate::kernel::wire::WireError;

mod error;
mod retry;
mod stream;
#[cfg(test)]
mod tests;
mod types;

pub use retry::{MAX_ATTEMPTS, RetryPolicy, retry_delay_ms};
pub use stream::{StreamOptions, stream, stream_with};
pub use types::{Request, StreamDelta, StreamResult, ToolCallAccum, ToolDef, Usage};

#[derive(Debug, Clone)]
pub enum LlmError {
    Catalog(CatalogError),
    Secret(SecretError),
    MissingCredential(String),
    Transport(TransportError),
    Wire(WireError),
    Cancelled,
    Provider {
        message: String,
        retryable: bool,
        overflow: bool,
        cutoff: bool,
        status: Option<u16>,
    },
}

impl LlmError {
    pub fn retryable(&self) -> bool {
        match self {
            LlmError::Transport(e) => e.retryable,
            LlmError::Wire(e) => e.retryable,
            LlmError::Provider { retryable, .. } => *retryable,
            _ => false,
        }
    }

    pub fn overflow(&self) -> bool {
        match self {
            LlmError::Provider { overflow, .. } => *overflow,
            LlmError::Wire(e) => {
                let m = e.message.to_ascii_lowercase();
                m.contains("context") && (m.contains("length") || m.contains("token"))
            }
            LlmError::Transport(e) => {
                let m = e.message.to_ascii_lowercase();
                m.contains("context") && (m.contains("length") || m.contains("token"))
            }
            _ => false,
        }
    }

    pub fn cutoff(&self) -> bool {
        matches!(self, LlmError::Provider { cutoff: true, .. })
    }

    fn retry_after_ms(&self) -> Option<u64> {
        match self {
            LlmError::Transport(e) => e.retry_after_ms,
            LlmError::Wire(e) => e.retry_after_ms,
            _ => None,
        }
    }
}

#[derive(Default)]
struct StreamOpts {
    spec_override: Option<ModelSpec>,
    key_override: Option<String>,
    policy: Option<RetryPolicy>,
    effort: String,
    fast: bool,
    prompt_cache: PromptCache,
    cache_key: String,
}

impl RetryPolicy {
    #[cfg(test)]
    fn zero_delay() -> Self {
        Self {
            max_attempts: MAX_ATTEMPTS,
            base_delay: Duration::ZERO,
            max_delay: Duration::ZERO,
            max_retry_after: Duration::ZERO,
        }
    }

    /// Delay after failed attempt (1-based). Honors bounded Retry-After.
    fn delay_after(&self, failed_attempt: u32, retry_after_ms: Option<u64>) -> Duration {
        if let Some(ms) = retry_after_ms {
            return Duration::from_millis(ms).min(self.max_retry_after);
        }
        let exp = self
            .base_delay
            .checked_mul(
                1u32.checked_shl(failed_attempt.saturating_sub(1))
                    .unwrap_or(u32::MAX),
            )
            .unwrap_or(self.max_delay);
        exp.min(self.max_delay)
    }
}
