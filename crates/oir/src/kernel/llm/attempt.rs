//! One streaming attempt: wire build, transport wait, SSE parsing.
//! Split from `stream` to keep both files under the line gate;
//! `stream_loop` boxes `run_attempt` so its frame does not inflate the
//! per-session wait (W-12).

use tokio_util::sync::CancellationToken;

use super::{LlmError, Request, StreamDelta, StreamOpts, StreamResult};
use crate::kernel::catalog::{CatalogError, Credential, ModelSpec};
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

/// Per-stream constants: the credential, wire kind and wire options stay
/// the same across retries, so they are resolved once per stream (C-1).
pub(super) struct Resolved<'a> {
    spec: &'a ModelSpec,
    key: String,
    kind: WireKind,
    wire_opts: WireOptions,
}

impl<'a> Resolved<'a> {
    pub(super) fn new(opts: &StreamOpts<'a>, model_id: &str) -> Result<Self, LlmError> {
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
                cache_retention: opts.cache_retention,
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

/// One attempt's outcome plus the serialized messages to restore before
/// a retry rebuilds the wire request (`Some` only on the owned path,
/// once the messages tree was stripped for the transport wait).
pub(super) struct AttemptDone {
    pub(super) result: Result<StreamResult, (LlmError, bool)>,
    pub(super) saved_messages: Option<String>,
}

pub(super) async fn run_attempt(
    req: &mut Request,
    strip_messages: bool,
    on_delta: &mut dyn FnMut(StreamDelta),
    cancel: &CancellationToken,
    prepared: &Resolved<'_>,
) -> AttemptDone {
    let wire_req = match crate::kernel::wire::build(
        prepared.kind,
        prepared.spec,
        &prepared.key,
        req,
        &prepared.wire_opts,
    ) {
        Ok(wire_req) => wire_req,
        Err(e) => {
            return AttemptDone {
                result: Err((LlmError::Wire(e), false)),
                saved_messages: None,
            };
        }
    };
    // Owned path: the wire request now holds the serialized body, so the
    // messages tree can go for the wait; the retry loop restores it from
    // this compact string if a retry rebuilds the request.
    let saved_messages = if strip_messages {
        let taken = std::mem::replace(&mut req.messages, serde_json::Value::Null);
        Some(taken.to_string())
    } else {
        None
    };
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
        return AttemptDone {
            result: Err((LlmError::Cancelled, got_output)),
            saved_messages,
        };
    }
    if let Some(e) = parser_error {
        if e.message.to_ascii_lowercase().contains("context") {
            return AttemptDone {
                result: Err((
                    LlmError::Provider {
                        overflow: true,
                        cutoff: false,
                        retryable: e.retryable,
                        status: e.status,
                        message: e.message,
                    },
                    got_output,
                )),
                saved_messages,
            };
        }
        return AttemptDone {
            result: Err((LlmError::Wire(e), got_output)),
            saved_messages,
        };
    }
    if let Err(e) = transport_result {
        return AttemptDone {
            result: Err((LlmError::Transport(e), got_output)),
            saved_messages,
        };
    }
    let t_done = std::time::Instant::now();
    let mut result = match parser.finish() {
        Ok(result) => result,
        Err(e) => {
            return AttemptDone {
                result: Err((LlmError::Wire(e), got_output)),
                saved_messages,
            };
        }
    };
    if let Some(first) = t_first {
        result.ttft_ms = Some(elapsed_ms(t_req, first));
        result.decode_ms = Some(elapsed_ms(first, t_done));
    }
    on_delta(StreamDelta::Done {
        stop_reason: result.stop_reason.clone(),
        usage: result.usage,
    });
    AttemptDone {
        result: Ok(result),
        saved_messages,
    }
}

fn elapsed_ms(from: std::time::Instant, to: std::time::Instant) -> u64 {
    u64::try_from(to.duration_since(from).as_millis()).unwrap_or(u64::MAX)
}
