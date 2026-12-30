//! Model catalog (owner: OIR-14 / M1-T3, OIR-65).
//!
//! A ModelSpec is produced only by explicit config (Config::resolve_model):
//! a configured model id maps to a configured provider (api, base_url,
//! credential) plus per-model caps. There is no id-prefix guessing.

use std::fmt;
use std::str::FromStr;
use std::sync::Arc;

mod caps;
pub use caps::*;

/// Wire API a model speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireApi {
    /// OpenAI-compatible chat completions (acme gateway).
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
        match self {
            WireApi::Completions => "openai-compatible",
            WireApi::Anthropic => "anthropic",
            WireApi::Responses => "responses",
            WireApi::Gemini => "gemini",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        s.parse().ok()
    }
}

impl fmt::Display for WireApi {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for WireApi {
    type Err = CatalogError;

    fn from_str(s: &str) -> Result<Self, CatalogError> {
        match s.trim().to_ascii_lowercase().as_str() {
            "openai-compatible" => Ok(WireApi::Completions),
            "anthropic" => Ok(WireApi::Anthropic),
            "responses" => Ok(WireApi::Responses),
            "gemini" => Ok(WireApi::Gemini),
            other => Err(CatalogError::UnknownWireApi(other.to_owned())),
        }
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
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
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "speed" => Some(FastMode::Speed),
            "service_tier" => Some(FastMode::ServiceTier),
            "none" => Some(FastMode::None),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            FastMode::Speed => "speed",
            FastMode::ServiceTier => "service_tier",
            FastMode::None => "none",
        }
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    UnknownModel { id: String, known: Vec<String> },
    UnknownProvider { model: String, provider: String },
    UnknownWireApi(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CatalogError::UnknownModel { id, known } => {
                if known.is_empty() {
                    write!(f, "unknown model: {id} (no models configured)")
                } else {
                    write!(
                        f,
                        "unknown model: {id} (configured models: {})",
                        known.join(", ")
                    )
                }
            }
            CatalogError::UnknownProvider { model, provider } => {
                write!(f, "model {model} references unknown provider: {provider}")
            }
            CatalogError::UnknownWireApi(s) => write!(
                f,
                "unknown wire api: {s} (expected one of openai-compatible, anthropic, responses, gemini)"
            ),
        }
    }
}

impl std::error::Error for CatalogError {}

#[cfg(test)]
mod tests {
    use super::{CatalogError, FastMode, WireApi};

    #[test]
    fn wire_api_parse_accepts_only_canonical_names() {
        assert_eq!(
            WireApi::parse("openai-compatible"),
            Some(WireApi::Completions)
        );
        assert_eq!(WireApi::parse(" Anthropic "), Some(WireApi::Anthropic));
        assert_eq!(WireApi::parse("responses"), Some(WireApi::Responses));
        assert_eq!(WireApi::parse("gemini"), Some(WireApi::Gemini));
        assert_eq!(WireApi::parse("completions"), None);
        assert_eq!(WireApi::parse("openai"), None);
        assert_eq!(WireApi::parse("bogus"), None);
        assert_eq!(WireApi::Completions.as_str(), "openai-compatible");
        let err = CatalogError::UnknownWireApi("bogus".to_owned()).to_string();
        assert!(err.contains("openai-compatible"), "{err}");
        assert!(err.contains("anthropic"), "{err}");
        assert!(err.contains("responses"), "{err}");
        assert!(err.contains("gemini"), "{err}");
    }

    #[test]
    fn fast_mode_parse_values() {
        assert_eq!(FastMode::parse("speed"), Some(FastMode::Speed));
        assert_eq!(FastMode::parse("service_tier"), Some(FastMode::ServiceTier));
        assert_eq!(FastMode::parse("none"), Some(FastMode::None));
        assert_eq!(FastMode::parse("bogus"), None);
    }

    #[test]
    fn unknown_model_error_lists_known() {
        let err = CatalogError::UnknownModel {
            id: "bogus-model".to_owned(),
            known: vec!["group/flash".to_owned(), "gpt-5".to_owned()],
        }
        .to_string();
        assert!(err.contains("bogus-model"), "{err}");
        assert!(err.contains("group/flash"), "{err}");
        assert!(err.contains("gpt-5"), "{err}");
    }
}
