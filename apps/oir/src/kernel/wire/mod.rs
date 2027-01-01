//! Wire adapters (owner: OIR-14 / M1-T3): request construction and SSE
//! event parsing for each provider wire API.

pub(crate) mod accum;
pub mod anthropic;
pub mod completions;
pub mod gemini;
pub mod responses;
pub mod usage;

mod effort;
pub(crate) mod json;
pub use effort::resolve_effort;

/// A built HTTP request ready for transport::post_stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{message}")]
pub struct WireError {
    pub message: String,
    pub retryable: bool,
    pub retry_after_ms: Option<u64>,
    pub status: Option<u16>,
}

impl WireError {
    pub fn new(message: impl Into<String>, retryable: bool) -> Self {
        Self {
            message: message.into(),
            retryable,
            retry_after_ms: None,
            status: None,
        }
    }

    pub fn provider(message: impl Into<String>, retryable: bool) -> Self {
        Self::new(message, retryable)
    }
}

use crate::kernel::catalog::{Compat, ModelSpec, SessionAffinityFormat, WireApi};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;

/// Config-derived request options emitted by the wire builders (effort /
/// fast / cache_retention / cache_key).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WireOptions {
    pub effort: String,
    pub fast: bool,
    pub cache_retention: CacheRetention,
    pub cache_key: String,
}

/// Fast tier value to send ("priority" when unset, oi `fastTier`).
pub fn fast_tier(model: &ModelSpec) -> &str {
    if model.caps.fast_tier.is_empty() {
        "priority"
    } else {
        &model.caps.fast_tier
    }
}

/// First line of `s`, at most `max` bytes on a char boundary (oi
/// `util.firstLine`, used for `prompt_cache_key`).
pub fn first_line(s: &str, max: usize) -> &str {
    crate::kernel::wire::json::clip_bytes(s.split('\n').next().unwrap_or(""), max)
}

/// Session-affinity headers for a wire (pi-shaped): the value is the full
/// session id, untruncated; empty when sid is empty or retention is None.
/// Completions/anthropic are gated on send_session_affinity_headers;
/// responses has no boolean gate and sends whenever sid is present.
pub fn session_headers(
    compat: &Compat,
    kind: WireKind,
    sid: &str,
    retention: CacheRetention,
) -> Vec<(String, String)> {
    use SessionAffinityFormat::{OpenAi, OpenAiNoSession, OpenRouter};
    if sid.is_empty() || retention == CacheRetention::None {
        return Vec::new();
    }
    let names: &[&str] = match kind {
        WireKind::Completions => {
            if !compat.send_session_affinity_headers {
                return Vec::new();
            }
            match compat.session_affinity_format {
                OpenRouter => &["x-session-id"],
                OpenAiNoSession => &["x-client-request-id", "x-session-affinity"],
                OpenAi => &["session_id", "x-client-request-id", "x-session-affinity"],
            }
        }
        WireKind::Responses => match compat.session_affinity_format {
            OpenRouter => &["x-session-id"],
            OpenAiNoSession => &["x-client-request-id"],
            OpenAi => &["session-id", "x-client-request-id"],
        },
        WireKind::Anthropic => {
            if !compat.send_session_affinity_headers {
                return Vec::new();
            }
            if compat.session_affinity_format == OpenRouter {
                &["x-session-id"]
            } else {
                &["x-session-affinity"]
            }
        }
        WireKind::Gemini => &[],
    };
    names
        .iter()
        .map(|name| ((*name).to_owned(), sid.to_owned()))
        .collect()
}

/// "24h" long-retention value when retention is Long and the model
/// supports long cache retention (independent of prompt_cache_key mode).
pub(crate) fn long_cache_retention(
    retention: CacheRetention,
    compat: &Compat,
) -> Option<&'static str> {
    (retention == CacheRetention::Long && compat.supports_long_cache_retention).then_some("24h")
}

/// POST {base_url}/{path} with the provider's headers and serialized body.
pub fn wire_request(
    model: &ModelSpec,
    path: &str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) -> WireRequest {
    WireRequest {
        url: format!("{}/{path}", model.base_url.trim_end_matches('/')),
        headers,
        body,
    }
}

/// JSON + SSE headers, the provider's auth headers (`extra`), and the
/// session-affinity headers for the wire.
pub fn wire_headers(
    extra: &[(&str, &str)],
    compat: &Compat,
    kind: WireKind,
    opts: &WireOptions,
) -> Vec<(String, String)> {
    let mut headers: Vec<(String, String)> = [
        ("content-type", "application/json"),
        ("accept", "text/event-stream"),
    ]
    .into_iter()
    .chain(extra.iter().copied())
    .map(|(k, v)| (k.to_owned(), v.to_owned()))
    .collect();
    headers.extend(session_headers(
        compat,
        kind,
        &opts.cache_key,
        opts.cache_retention,
    ));
    headers
}

/// Concrete wire adapter selected for a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WireKind {
    Anthropic,
    Completions,
    Responses,
    Gemini,
}

/// Select the adapter by the spec's catalog wire, one-to-one.
pub fn select(spec: &ModelSpec) -> WireKind {
    match spec.wire {
        WireApi::Anthropic => WireKind::Anthropic,
        WireApi::Completions => WireKind::Completions,
        WireApi::Responses => WireKind::Responses,
        WireApi::Gemini => WireKind::Gemini,
    }
}

/// Build the request for the selected kind.
pub fn build(
    kind: WireKind,
    model: &ModelSpec,
    key: &str,
    req: &Request,
    opts: &WireOptions,
) -> Result<WireRequest, WireError> {
    match kind {
        WireKind::Anthropic => anthropic::build_request(model, key, req, opts),
        WireKind::Completions => completions::build_request(model, key, req, opts),
        WireKind::Responses => responses::build_request(model, key, req, opts),
        WireKind::Gemini => gemini::build_request(model, key, req, opts),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/kernel/wire/headers_tests.rs"]
mod headers_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/wire/pi_matrix_tests.rs"]
mod pi_matrix_tests;

#[cfg(test)]
#[path = "../../../tests/unit/kernel/wire/mod_inline_tests.rs"]
mod tests;
