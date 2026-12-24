use tokio_util::sync::CancellationToken;

use super::{LlmError, Request, RetryPolicy, StreamDelta, StreamOpts, StreamResult};
use crate::kernel::catalog::ModelSpec;
use crate::kernel::config::PromptCache;
use crate::kernel::transport::StreamRequest;
use crate::kernel::wire::{WireError, WireKind, anthropic, completions, gemini, responses};

enum Parser {
    Anthropic(anthropic::AnthropicParser),
    Completions(completions::CompletionsParser),
    Responses(responses::ResponsesParser),
    Gemini(gemini::GeminiParser),
}

impl Parser {
    fn handle(
        &mut self,
        ev: &crate::kernel::transport::SseEvent,
    ) -> Result<Vec<StreamDelta>, WireError> {
        match self {
            Parser::Anthropic(p) => p.handle(ev),
            Parser::Completions(p) => p.handle(ev),
            Parser::Responses(p) => p.handle(ev),
            Parser::Gemini(p) => p.handle(ev),
        }
    }

    fn finish(self) -> Result<StreamResult, WireError> {
        match self {
            Parser::Anthropic(p) => p.finish(),
            Parser::Completions(p) => p.finish(),
            Parser::Responses(p) => p.finish(),
            Parser::Gemini(p) => p.finish(),
        }
    }
}

/// Public stream overrides (wave-2 seam): pin a resolved spec (e.g. a
/// Config.base_url override or a local mock provider), a credential, or a
/// retry policy. None fields fall back to catalog/secrets/default policy.
#[derive(Debug, Clone, Default)]
pub struct StreamOptions {
    pub spec: Option<ModelSpec>,
    pub api_key: Option<String>,
    pub policy: Option<RetryPolicy>,
    /// Configured effort level (clamped by model caps at the wire).
    pub effort: String,
    /// Configured fast mode switch (gated by model caps at the wire).
    pub fast: bool,
    /// Configured prompt-cache policy (5m / 1h / off).
    pub prompt_cache: PromptCache,
    /// Session id used as the prompt cache key.
    pub cache_key: String,
}

impl From<&StreamOptions> for StreamOpts {
    fn from(o: &StreamOptions) -> Self {
        Self {
            spec_override: o.spec.clone(),
            key_override: o.api_key.clone(),
            policy: o.policy.clone(),
            effort: o.effort.clone(),
            fast: o.fast,
            prompt_cache: o.prompt_cache,
            cache_key: o.cache_key.clone(),
        }
    }
}

/// Stream a completion, forwarding deltas to on_delta. Retries at most
/// 8 attempts, only on retryable errors before any output delta.
pub async fn stream(
    req: Request,
    on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
) -> Result<StreamResult, LlmError> {
    stream_with(req, on_delta, cancel, &StreamOptions::default()).await
}

/// Stream with explicit overrides; see StreamOptions.
pub async fn stream_with(
    req: Request,
    on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
    opts: &StreamOptions,
) -> Result<StreamResult, LlmError> {
    stream_inner(req, on_delta, cancel, StreamOpts::from(opts)).await
}

pub(super) async fn stream_inner(
    req: Request,
    mut on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
    opts: StreamOpts,
) -> Result<StreamResult, LlmError> {
    let policy = opts.policy.clone().unwrap_or_default();
    let max_attempts = policy.max_attempts.max(1);
    let mut attempt: u32 = 0;
    loop {
        attempt += 1;
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let attempt_result = run_attempt(&req, &mut on_delta, cancel, &opts).await;
        match attempt_result {
            Ok(result) => return Ok(result),
            Err((err, got_output)) => {
                let retryable = err.retryable() && !got_output && !cancel.is_cancelled();
                if !retryable || attempt >= max_attempts {
                    if cancel.is_cancelled() {
                        return Err(LlmError::Cancelled);
                    }
                    return Err(err);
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

async fn run_attempt(
    req: &Request,
    on_delta: &mut dyn FnMut(StreamDelta),
    cancel: &CancellationToken,
    opts: &StreamOpts,
) -> Result<StreamResult, (LlmError, bool)> {
    let spec: ModelSpec = match &opts.spec_override {
        Some(spec) => spec.clone(),
        None => crate::kernel::catalog::resolve(&req.model).map_err(|e| (e.into(), false))?,
    };
    let key: String = if let Some(k) = &opts.key_override {
        k.clone()
    } else {
        let name = spec.secret_name.clone();
        let joined = tokio::task::spawn_blocking(move || crate::kernel::secrets::get(&name)).await;
        let looked_up = joined.map_err(|_| {
            (
                LlmError::Secret(crate::kernel::secrets::SecretError::SpawnFailed),
                false,
            )
        })?;
        looked_up
            .map_err(|e| (LlmError::Secret(e), false))?
            .ok_or_else(|| (LlmError::MissingCredential(spec.secret_name.clone()), false))?
    };
    let kind = crate::kernel::wire::select(&spec);
    let wire_opts = crate::kernel::wire::WireOptions {
        effort: opts.effort.clone(),
        fast: opts.fast,
        prompt_cache: opts.prompt_cache,
        cache_key: opts.cache_key.clone(),
    };
    let wire_req = crate::kernel::wire::build(kind, &spec, &key, req, &wire_opts)
        .map_err(|e| (LlmError::Wire(e), false))?;
    let mut parser = match kind {
        WireKind::Anthropic => Parser::Anthropic(anthropic::AnthropicParser::new()),
        WireKind::Completions => Parser::Completions(completions::CompletionsParser::new()),
        WireKind::Responses => Parser::Responses(responses::ResponsesParser::new()),
        WireKind::Gemini => Parser::Gemini(gemini::GeminiParser::new()),
    };
    let mut got_output = false;
    let mut parser_error: Option<WireError> = None;
    let transport_result = crate::kernel::transport::post_stream(
        StreamRequest {
            url: wire_req.url,
            headers: wire_req.headers,
            body: wire_req.body,
        },
        cancel,
        |ev| {
            if parser_error.is_some() {
                return;
            }
            match parser.handle(ev) {
                Ok(deltas) => {
                    for delta in deltas {
                        got_output = true;
                        on_delta(delta);
                    }
                }
                Err(e) => parser_error = Some(e),
            }
        },
    )
    .await;
    if cancel.is_cancelled() {
        return Err((LlmError::Cancelled, got_output));
    }
    if let Some(e) = parser_error {
        if e.message.to_ascii_lowercase().contains("context") {
            return Err((
                LlmError::Provider {
                    overflow: true,
                    cutoff: false,
                    retryable: e.retryable,
                    status: e.status,
                    message: e.message,
                },
                got_output,
            ));
        }
        return Err((LlmError::Wire(e), got_output));
    }
    if let Err(e) = transport_result {
        return Err((LlmError::Transport(e), got_output));
    }
    let result = parser
        .finish()
        .map_err(|e| (LlmError::Wire(e), got_output))?;
    on_delta(StreamDelta::Done {
        stop_reason: result.stop_reason.clone(),
        usage: result.usage,
    });
    Ok(result)
}
