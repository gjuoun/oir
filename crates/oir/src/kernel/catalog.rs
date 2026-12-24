//! Model catalog (owner: OIR-14 / M1-T3).
//!
//! In-memory, small: maps a model id to a ModelSpec (wire API, base URL,
//! keychain secret name). No remote cache or provider-file parsing in M1.

use std::fmt;
use std::str::FromStr;

/// Wire API a model speaks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WireApi {
    /// OpenAI-compatible chat completions (magpie gateway).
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
            WireApi::Completions => "completions",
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
            "completions" | "openai" | "openai-compatible" | "openai_compatible" => {
                Ok(WireApi::Completions)
            }
            "anthropic" | "messages" => Ok(WireApi::Anthropic),
            "responses" => Ok(WireApi::Responses),
            "gemini" => Ok(WireApi::Gemini),
            other => Err(CatalogError::UnknownWireApi(other.to_owned())),
        }
    }
}

/// How a model's fast tier is requested on its wire API (oi FastMode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FastMode {
    /// No fast tier is sent.
    #[default]
    None,
    /// Anthropic Messages: `"speed": "fast"`.
    Speed,
    /// OpenAI-style APIs: `"service_tier": <tier>`.
    ServiceTier,
}

/// Minimal model capabilities (oir has no models.json). The conservative
/// default sends nothing beyond the base request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ModelCaps {
    /// Whether reasoning options (effort / thinking) apply.
    pub reasoning: bool,
    /// Accepted effort levels (empty = accept the configured effort as-is).
    pub efforts: &'static [&'static str],
    pub fast: FastMode,
    /// Service tier for `FastMode::ServiceTier` ("priority" when empty).
    pub fast_tier: &'static str,
}

const fn caps(
    reasoning: bool,
    efforts: &'static [&'static str],
    fast: FastMode,
    fast_tier: &'static str,
) -> ModelCaps {
    ModelCaps {
        reasoning,
        efforts,
        fast,
        fast_tier,
    }
}

const CAPS_ANTHROPIC: ModelCaps = caps(true, &[], FastMode::Speed, "");
// Magpie/slash: reasoning yes, no fast tier (a gateway can reject an unknown
// service_tier; answers Q2).
const CAPS_MAGPIE: ModelCaps = caps(true, &[], FastMode::None, "");
const CAPS_RESPONSES: ModelCaps = caps(true, &[], FastMode::ServiceTier, "priority");
const CAPS_GEMINI3: ModelCaps = caps(true, &["low", "medium", "high"], FastMode::None, "");
const CAPS_GEMINI25: ModelCaps = caps(true, &[], FastMode::None, "");

/// One resolvable model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelSpec {
    pub id: String,
    pub wire: WireApi,
    pub base_url: String,
    /// Keychain account name for this model's credential (service oi).
    pub secret_name: String,
    /// Capability gates for effort / fast / thinking options.
    pub caps: ModelCaps,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogError {
    UnknownModel(String),
    UnknownWireApi(String),
}

impl fmt::Display for CatalogError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CatalogError::UnknownModel(id) => write!(f, "unknown model: {id}"),
            CatalogError::UnknownWireApi(s) => write!(f, "unknown wire api: {s}"),
        }
    }
}

impl std::error::Error for CatalogError {}

/// Resolve a model id to its spec.
///
/// - claude-*: Anthropic Messages API, secret anthropic.
/// - any magpie-hosted id (group/flash, deepseek/deepseek-flash, ...): the
///   magpie completions gateway, secret magpie. Checked before the bare
///   gpt-/gemini- prefixes below, so devin/gpt-* and google/models/gemini-*
///   stay magpie Completions.
/// - gpt-*, o1*, o3*, o4*, codex*: OpenAI Responses API, secret openai.
/// - gemini-*: Google Gemini API, secret gemini.
pub fn resolve(model: &str) -> Result<ModelSpec, CatalogError> {
    let id = model.trim();
    if id.starts_with("claude-") {
        return Ok(ModelSpec {
            id: id.to_owned(),
            wire: WireApi::Anthropic,
            base_url: "https://api.anthropic.com/v1".to_owned(),
            secret_name: "anthropic".to_owned(),
            caps: CAPS_ANTHROPIC,
        });
    }
    if id == "group/flash" || id.contains('/') {
        return Ok(ModelSpec {
            id: id.to_owned(),
            wire: WireApi::Completions,
            base_url: "http://qinglong:3425/v1".to_owned(),
            secret_name: "magpie".to_owned(),
            caps: CAPS_MAGPIE,
        });
    }
    if id.starts_with("gpt-")
        || id.starts_with("o1")
        || id.starts_with("o3")
        || id.starts_with("o4")
        || id.starts_with("codex")
    {
        return Ok(ModelSpec {
            id: id.to_owned(),
            wire: WireApi::Responses,
            base_url: "https://api.openai.com/v1".to_owned(),
            secret_name: "openai".to_owned(),
            caps: CAPS_RESPONSES,
        });
    }
    if id.starts_with("gemini-") {
        let caps = if id.starts_with("gemini-3") {
            CAPS_GEMINI3
        } else {
            CAPS_GEMINI25
        };
        return Ok(ModelSpec {
            id: id.to_owned(),
            wire: WireApi::Gemini,
            base_url: "https://generativelanguage.googleapis.com/v1beta".to_owned(),
            secret_name: "gemini".to_owned(),
            caps,
        });
    }
    Err(CatalogError::UnknownModel(id.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::{CatalogError, WireApi, resolve};

    #[test]
    fn catalog_resolve_magpie() {
        let spec = resolve("group/flash").expect("magpie resolves");
        assert_eq!(spec.id, "group/flash");
        assert_eq!(spec.wire, WireApi::Completions);
        assert_eq!(spec.wire.as_str(), "completions");
        assert_eq!(spec.base_url, "http://qinglong:3425/v1");
        assert_eq!(spec.secret_name, "magpie");
    }

    #[test]
    fn catalog_resolve_anthropic() {
        let spec = resolve("claude-sonnet-4-5").expect("claude resolves");
        assert_eq!(spec.id, "claude-sonnet-4-5");
        assert_eq!(spec.wire, WireApi::Anthropic);
        assert_eq!(spec.wire.as_str(), "anthropic");
        assert_eq!(spec.base_url, "https://api.anthropic.com/v1");
        assert_eq!(spec.secret_name, "anthropic");
    }

    #[test]
    fn catalog_resolve_magpie_model_id() {
        let spec = resolve("deepseek/deepseek-flash").expect("magpie model id resolves");
        assert_eq!(spec.id, "deepseek/deepseek-flash");
        assert_eq!(spec.wire, WireApi::Completions);
        assert_eq!(spec.base_url, "http://qinglong:3425/v1");
        assert_eq!(spec.secret_name, "magpie");
    }

    #[test]
    fn catalog_resolve_responses() {
        for id in ["gpt-5", "o1-mini", "o3", "o4-mini", "codex-1"] {
            let spec = resolve(id).expect("responses model resolves");
            assert_eq!(spec.id, id);
            assert_eq!(spec.wire, WireApi::Responses, "{id}");
            assert_eq!(spec.wire.as_str(), "responses");
            assert_eq!(spec.base_url, "https://api.openai.com/v1");
            assert_eq!(spec.secret_name, "openai");
        }
    }

    #[test]
    fn catalog_resolve_gemini() {
        let spec = resolve("gemini-2.5-pro").expect("gemini resolves");
        assert_eq!(spec.id, "gemini-2.5-pro");
        assert_eq!(spec.wire, WireApi::Gemini);
        assert_eq!(spec.wire.as_str(), "gemini");
        assert_eq!(
            spec.base_url,
            "https://generativelanguage.googleapis.com/v1beta"
        );
        assert_eq!(spec.secret_name, "gemini");
    }

    #[test]
    fn catalog_resolve_magpie_slash_before_gpt_gemini_prefixes() {
        for id in ["devin/gpt-6-2-astra", "google/models/gemini-3.8-flash"] {
            let spec = resolve(id).expect("magpie slash id resolves");
            assert_eq!(spec.id, id);
            assert_eq!(spec.wire, WireApi::Completions, "{id} stays magpie");
            assert_eq!(spec.base_url, "http://qinglong:3425/v1");
            assert_eq!(spec.secret_name, "magpie");
        }
    }

    #[test]
    fn catalog_resolve_unknown_model_errors() {
        assert_eq!(
            resolve("bogus-model"),
            Err(CatalogError::UnknownModel("bogus-model".to_owned()))
        );
        assert_eq!(WireApi::parse("completions"), Some(WireApi::Completions));
        assert_eq!(WireApi::parse("anthropic"), Some(WireApi::Anthropic));
        assert_eq!(WireApi::parse("responses"), Some(WireApi::Responses));
        assert_eq!(WireApi::parse("gemini"), Some(WireApi::Gemini));
        assert_eq!(WireApi::parse("bogus"), None);
    }
}
