//! Wire adapters (owner: OIR-14 / M1-T3): request construction and SSE
//! event parsing for each provider wire API.

pub mod anthropic;
pub mod completions;
pub mod gemini;
pub mod responses;
pub mod usage;

mod effort;
pub use effort::resolve_effort;

use std::fmt;

/// A built HTTP request ready for transport::post_stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireRequest {
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for WireError {}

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
    let line = s.split('\n').next().unwrap_or("");
    if line.len() <= max {
        return line;
    }
    let mut cut = max;
    while cut > 0 && !line.is_char_boundary(cut) {
        cut -= 1;
    }
    &line[..cut]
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
mod headers_tests;
#[cfg(test)]
mod pi_matrix_tests;

#[cfg(test)]
mod tests {
    use super::{WireKind, select};
    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};

    fn spec(id: &str, wire: WireApi) -> ModelSpec {
        ModelSpec {
            id: id.to_owned(),
            wire,
            base_url: String::new(),
            credential: Credential::ApiKey(String::new()),
            caps: ModelCaps::default(),
        }
    }

    #[test]
    fn wire_select_maps_each_catalog_wire() {
        assert_eq!(
            select(&spec("claude-sonnet-4-5", WireApi::Anthropic)),
            WireKind::Anthropic
        );
        assert_eq!(
            select(&spec("group/flash", WireApi::Completions)),
            WireKind::Completions
        );
        assert_eq!(
            select(&spec("gpt-5", WireApi::Responses)),
            WireKind::Responses
        );
        assert_eq!(
            select(&spec("gemini-2.5-pro", WireApi::Gemini)),
            WireKind::Gemini
        );
        // No id-prefix guessing: the catalog wire field is authoritative.
        assert_eq!(
            select(&spec("gpt-5", WireApi::Completions)),
            WireKind::Completions
        );
        assert_eq!(
            select(&spec("devin/gpt-6-2-astra", WireApi::Completions)),
            WireKind::Completions
        );
        assert_eq!(
            select(&spec("devin/gpt-6-2-astra", WireApi::Responses)),
            WireKind::Responses
        );
    }

    #[test]
    fn config_bind_catalog_caps() {
        use super::{fast_tier, resolve_effort};
        use crate::kernel::catalog::{Credential, FastMode, ModelCaps, ModelSpec};

        fn with_caps(id: &str, caps: ModelCaps) -> ModelSpec {
            ModelSpec {
                id: id.to_owned(),
                wire: WireApi::Completions,
                base_url: String::new(),
                credential: Credential::ApiKey(String::new()),
                caps,
            }
        }
        fn caps(fast: FastMode, efforts: &[&str]) -> ModelCaps {
            ModelCaps {
                reasoning: true,
                efforts: efforts.iter().map(|s| (*s).to_owned()).collect(),
                fast,
                fast_tier: "priority".to_owned(),
                ..ModelCaps::default()
            }
        }

        let default = ModelCaps::default();
        assert!(!default.reasoning);
        assert_eq!(default.efforts, [] as [String; 0]);
        assert_eq!(default.fast, FastMode::None);
        assert_eq!(default.fast_tier, "");

        let claude = with_caps("claude-sonnet-4-5", caps(FastMode::Speed, &[]));
        assert!(claude.caps.reasoning);
        assert_eq!(claude.caps.efforts, [] as [String; 0]);
        assert_eq!(claude.caps.fast, FastMode::Speed);

        let acme = with_caps("group/flash", caps(FastMode::None, &[]));
        assert!(acme.caps.reasoning);
        assert_eq!(acme.caps.fast, FastMode::None, "acme must not send fast");

        let gpt = with_caps("gpt-5", caps(FastMode::ServiceTier, &[]));
        assert!(gpt.caps.reasoning);
        assert_eq!(gpt.caps.fast, FastMode::ServiceTier);
        assert_eq!(fast_tier(&gpt), "priority");

        let gemini3 = with_caps(
            "gemini-3.1-pro",
            caps(FastMode::None, &["low", "medium", "high"]),
        );
        assert!(gemini3.caps.reasoning);
        assert_eq!(gemini3.caps.efforts, ["low", "medium", "high"]);
        assert_eq!(gemini3.caps.fast, FastMode::None);
        // Effort clamps to the accepted levels; unknown levels fall to the lowest.
        assert_eq!(resolve_effort(&gemini3, "medium"), "medium");
        assert_eq!(resolve_effort(&gemini3, "max"), "high");
        assert_eq!(resolve_effort(&gemini3, "bogus"), "low");

        let gemini25 = with_caps("gemini-2.5-pro", caps(FastMode::None, &[]));
        assert!(gemini25.caps.reasoning);
        assert_eq!(gemini25.caps.efforts, [] as [String; 0]);
        assert_eq!(resolve_effort(&gemini25, "low"), "low");
    }
}
