//! Model catalog (owner: OIR-14 / M1-T3, OIR-65).
//!
//! A ModelSpec is produced only by explicit config (Config::resolve_model):
//! a configured model id maps to a configured provider (api, base_url,
//! credential) plus per-model caps. There is no id-prefix guessing.

use std::sync::Arc;

mod caps;
pub use caps::*;

/// Wire API a model speaks.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, strum::Display, strum::EnumString, strum::IntoStaticStr,
)]
#[strum(serialize_all = "lowercase")]
pub enum WireApi {
    /// OpenAI-compatible chat completions (acme gateway).
    #[strum(serialize = "openai-compatible")]
    Completions,
    /// Anthropic Messages.
    Anthropic,
    /// OpenAI Responses.
    Responses,
    /// Google Gemini generateContent.
    Gemini,
}

impl WireApi {
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    pub fn parse(s: &str) -> Option<Self> {
        <Self as crate::NamedEnum>::parse(&s.trim().to_ascii_lowercase())
    }
}

/// Provider credential. Config loading resolves literal/${VAR}/!command
/// into `ApiKey` (OIR-191); `ApiKeyEnv` remains for manually built specs,
/// read from the process env at request time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Credential {
    ApiKey(String),
    ApiKeyEnv(String),
}

/// How a model's fast tier is requested on its wire API (oi FastMode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum FastMode {
    /// No fast tier is sent.
    #[default]
    None,
    /// Anthropic Messages: "speed": "fast".
    Speed,
    /// OpenAI-style APIs: "service_tier": <tier>.
    ServiceTier,
}

impl FastMode {
    pub fn as_str(self) -> &'static str {
        self.into()
    }

    pub fn parse(s: &str) -> Option<Self> {
        <Self as crate::NamedEnum>::parse(&s.trim().to_ascii_lowercase())
    }
}

/// One resolvable model (built from explicit provider/model config).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelSpec {
    pub id: String,
    pub wire: WireApi,
    pub base_url: String,
    pub credential: Credential,
    /// Capability gates for effort / fast / thinking options.
    pub caps: ModelCaps,
}

/// A model id fully resolved for one turn: the wire spec plus the
/// caps-derived turn limits (`max_tokens` / `context_window`).
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedModel {
    pub spec: ModelSpec,
    pub max_tokens: u32,
    pub context_window: i64,
}

/// Resolves a configured model id to its `ResolvedModel` (daemon seam;
/// `Err` names the model id — callers must not fall back silently).
pub type ModelResolver = Arc<dyn Fn(&str) -> Result<ResolvedModel, String> + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum CatalogError {
    #[error("unknown model: {id} ({})", known_suffix(.known))]
    UnknownModel { id: String, known: Vec<String> },
    #[error("model {model} references unknown provider: {provider}")]
    UnknownProvider { model: String, provider: String },
    #[error(
        "unknown wire api: {0} (expected one of openai-compatible, anthropic, responses, gemini)"
    )]
    UnknownWireApi(String),
}

fn known_suffix(known: &[String]) -> String {
    if known.is_empty() {
        "no models configured".to_owned()
    } else {
        format!("configured models: {}", known.join(", "))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/kernel/catalog/mod_inline_tests.rs"]
mod tests;
