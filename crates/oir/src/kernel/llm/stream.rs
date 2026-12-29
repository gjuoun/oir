use tokio_util::sync::CancellationToken;

use super::attempt::{Resolved, run_attempt};
use super::{LlmError, Request, RetryPolicy, StreamDelta, StreamOpts, StreamResult};
use crate::kernel::catalog::ModelSpec;
use crate::kernel::config::CacheRetention;

/// Public stream overrides (wave-2 seam): pin a resolved spec (from
/// Config::resolve_model or a local mock provider), a credential, or a
/// retry policy. The spec is required; api_key overrides its credential.
#[derive(Debug, Clone, Default)]
pub struct StreamOptions {
    pub spec: Option<ModelSpec>,
    pub api_key: Option<String>,
    pub policy: Option<RetryPolicy>,
    /// Configured effort level (clamped by model caps at the wire).
    pub effort: String,
    /// Configured fast mode switch (gated by model caps at the wire).
    pub fast: bool,
    /// Runtime cache retention (Short default; None only explicit).
    pub cache_retention: CacheRetention,
    /// Session id used as the prompt cache key.
    pub cache_key: String,
}

impl StreamOptions {
    /// Options for a compaction request: condensed compaction disables
    /// cache retention; cached compaction keeps the session retention
    /// (deliberate deviation from pi, which always uses none).
    #[must_use]
    pub fn for_compact_mode(&self, condensed: bool) -> Self {
        let mut opts = self.clone();
        if condensed {
            opts.cache_retention = CacheRetention::None;
        }
        opts
    }
}

impl<'a> From<&'a StreamOptions> for StreamOpts<'a> {
    fn from(o: &'a StreamOptions) -> Self {
        Self {
            spec_override: o.spec.as_ref(),
            key_override: o.api_key.as_deref(),
            policy: o.policy.as_ref(),
            effort: &o.effort,
            fast: o.fast,
            cache_retention: o.cache_retention,
            cache_key: &o.cache_key,
        }
    }
}

/// Stream with explicit overrides; see StreamOptions.
pub async fn stream_with(
    req: &Request,
    on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
    opts: &StreamOptions,
) -> Result<StreamResult, LlmError> {
    stream_inner(req, on_delta, cancel, opts).await
}

/// Stream with an owned request (W-12): after the wire request is built,
/// the messages value tree is serialized to a compact string and dropped
/// for the transport wait (it is otherwise retained per session while
/// the model thinks), then restored if a retry rebuilds the request.
pub async fn stream_with_owned(
    mut req: Request,
    on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
    opts: &StreamOptions,
) -> Result<StreamResult, LlmError> {
    stream_loop(&mut req, on_delta, cancel, opts, true).await
}

pub(super) async fn stream_inner(
    req: &Request,
    on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
    options: &StreamOptions,
) -> Result<StreamResult, LlmError> {
    // Borrowed path: the loop needs `&mut` to strip messages on the
    // owned path; clone once here (never strips). Hot turn steps use
    // `stream_with_owned` and pay no clone.
    let mut req = req.clone();
    stream_loop(&mut req, on_delta, cancel, options, false).await
}

async fn stream_loop(
    req: &mut Request,
    mut on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
    options: &StreamOptions,
    strip_messages: bool,
) -> Result<StreamResult, LlmError> {
    let opts = StreamOpts::from(options);
    let policy = opts.policy.cloned().unwrap_or_default();
    let max_attempts = policy.max_attempts.max(1);
    let resolved = Resolved::new(&opts, &req.model);
    let mut attempt: u32 = 0;
    let mut saved_messages: Option<String> = None;
    loop {
        attempt += 1;
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let attempt_result = match &resolved {
            // Boxed: run_attempt's frame (wire build + transport chain)
            // would otherwise sit inline in this frame for the whole
            // model wait, per concurrent session.
            Ok(prepared) => {
                let done = Box::pin(run_attempt(
                    req,
                    strip_messages,
                    &mut on_delta,
                    cancel,
                    prepared,
                ))
                .await;
                if done.saved_messages.is_some() {
                    saved_messages = done.saved_messages;
                }
                done.result
            }
            Err(err) => return Err(err.clone()),
        };
        match attempt_result {
            Ok(mut result) => {
                result.retries = attempt.saturating_sub(1);
                return Ok(result);
            }
            Err((err, got_output)) => {
                let retryable = err.retryable() && !got_output && !cancel.is_cancelled();
                if !retryable || attempt >= max_attempts {
                    if cancel.is_cancelled() {
                        return Err(LlmError::Cancelled);
                    }
                    return Err(err);
                }
                if let Some(saved) = saved_messages.take() {
                    req.messages = serde_json::from_str(&saved).unwrap_or(serde_json::Value::Null);
                }
                let delay = policy.delay_after(attempt, err.retry_after_ms());
                if !delay.is_zero() {
                    tokio::select! {
                        biased;
                        () = cancel.cancelled() => return Err(LlmError::Cancelled),
                        () = tokio::time::sleep(delay) => {}
                    }
                }
            }
        }
    }
}
