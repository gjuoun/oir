use tokio_util::sync::CancellationToken;

use super::{LlmError, Request, RetryPolicy, StreamDelta, StreamOpts, StreamResult};
use crate::kernel::catalog::{CatalogError, Credential, ModelSpec};
use crate::kernel::config::PromptCache;
use crate::kernel::transport::StreamRequest;
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, anthropic, completions, gemini, responses,
};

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
    /// Configured prompt-cache policy (5m / 1h / off).
    pub prompt_cache: PromptCache,
    /// Session id used as the prompt cache key.
    pub cache_key: String,
}

impl<'a> From<&'a StreamOptions> for StreamOpts<'a> {
    fn from(o: &'a StreamOptions) -> Self {
        Self {
            spec_override: o.spec.as_ref(),
            key_override: o.api_key.as_deref(),
            policy: o.policy.as_ref(),
            effort: &o.effort,
            fast: o.fast,
            prompt_cache: o.prompt_cache,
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

pub(super) async fn stream_inner(
    req: &Request,
    mut on_delta: impl FnMut(StreamDelta),
    cancel: &CancellationToken,
    options: &StreamOptions,
) -> Result<StreamResult, LlmError> {
    let opts = StreamOpts::from(options);
    let policy = opts.policy.cloned().unwrap_or_default();
    let max_attempts = policy.max_attempts.max(1);
    let resolved = Resolved::new(&opts, &req.model);
    let mut attempt: u32 = 0;
    loop {
        attempt += 1;
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled);
        }
        let attempt_result = match &resolved {
            Ok(prepared) => run_attempt(req, &mut on_delta, cancel, prepared).await,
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

/// Per-stream constants: the credential, wire kind and wire options stay
/// the same across retries, so they are resolved once per stream (C-1).
struct Resolved<'a> {
    spec: &'a ModelSpec,
    key: String,
    kind: WireKind,
    wire_opts: WireOptions,
}

impl<'a> Resolved<'a> {
    fn new(opts: &StreamOpts<'a>, model_id: &str) -> Result<Self, LlmError> {
        let Some(spec) = opts.spec_override else {
            return Err(LlmError::Catalog(CatalogError::UnknownModel {
                id: model_id.to_owned(),
                known: Vec::new(),
            }));
        };
        let key = match opts.key_override {
            Some(k) => k.to_owned(),
            None => resolve_credential(&spec.credential)?,
        };
        Ok(Self {
            spec,
            key,
            kind: crate::kernel::wire::select(spec),
            wire_opts: WireOptions {
                effort: opts.effort.to_owned(),
                fast: opts.fast,
                prompt_cache: opts.prompt_cache,
                cache_key: opts.cache_key.to_owned(),
            },
        })
    }
}

fn resolve_credential(credential: &Credential) -> Result<String, LlmError> {
    match credential {
        Credential::ApiKey(k) => Ok(k.clone()),
        Credential::ApiKeyEnv(var) => std::env::var(var)
            .ok()
            .filter(|v| !v.is_empty())
            .ok_or_else(|| {
                LlmError::MissingCredential(format!("environment variable {var} is not set"))
            }),
    }
}

async fn run_attempt(
    req: &Request,
    on_delta: &mut dyn FnMut(StreamDelta),
    cancel: &CancellationToken,
    prepared: &Resolved<'_>,
) -> Result<StreamResult, (LlmError, bool)> {
    let wire_req = crate::kernel::wire::build(
        prepared.kind,
        prepared.spec,
        &prepared.key,
        req,
        &prepared.wire_opts,
    )
    .map_err(|e| (LlmError::Wire(e), false))?;
    let mut parser = match prepared.kind {
        WireKind::Anthropic => Parser::Anthropic(anthropic::AnthropicParser::new()),
        WireKind::Completions => Parser::Completions(completions::CompletionsParser::new()),
        WireKind::Responses => Parser::Responses(responses::ResponsesParser::new()),
        WireKind::Gemini => Parser::Gemini(gemini::GeminiParser::new()),
    };
    let mut got_output = false;
    let mut parser_error: Option<WireError> = None;
    let t_req = std::time::Instant::now();
    let mut t_first: Option<std::time::Instant> = None;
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
                        if t_first.is_none()
                            && matches!(delta, StreamDelta::Text(_) | StreamDelta::Thinking(_))
                        {
                            t_first = Some(std::time::Instant::now());
                        }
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
    let t_done = std::time::Instant::now();
    let mut result = parser
        .finish()
        .map_err(|e| (LlmError::Wire(e), got_output))?;
    if let Some(first) = t_first {
        result.ttft_ms = Some(elapsed_ms(t_req, first));
        result.decode_ms = Some(elapsed_ms(first, t_done));
    }
    on_delta(StreamDelta::Done {
        stop_reason: result.stop_reason.clone(),
        usage: result.usage,
    });
    Ok(result)
}

fn elapsed_ms(from: std::time::Instant, to: std::time::Instant) -> u64 {
    u64::try_from(to.duration_since(from).as_millis()).unwrap_or(u64::MAX)
}
