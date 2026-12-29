//! Model capability types (OIR-67): pi-aligned model fields.

use std::collections::BTreeMap;

use super::FastMode;

/// Default context window when `contextWindow` is unset (tokens).
pub const DEFAULT_CONTEXT_WINDOW: i64 = 128_000;
/// Default max output tokens when `maxTokens` is unset.
pub const DEFAULT_MAX_TOKENS: u32 = 16_384;

/// Input modality a model accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InputModality {
    Text,
    Image,
}

impl InputModality {
    pub fn as_str(self) -> &'static str {
        match self {
            InputModality::Text => "text",
            InputModality::Image => "image",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "text" => Some(InputModality::Text),
            "image" => Some(InputModality::Image),
            _ => None,
        }
    }
}

/// Per-million-token prices in USD (pi `cost`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Cost {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

/// pi `thinkingLevelMap`: effort level -> provider value; `None` hides it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThinkingLevelMap {
    pub levels: BTreeMap<String, Option<String>>,
}

impl ThinkingLevelMap {
    pub fn is_empty(&self) -> bool {
        self.levels.is_empty()
    }

    pub fn get(&self, level: &str) -> Option<&Option<String>> {
        self.levels.get(level)
    }
}

/// Which request field carries the output token cap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MaxTokensField {
    #[default]
    MaxTokens,
    MaxCompletionTokens,
}

impl MaxTokensField {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "max_tokens" => Some(MaxTokensField::MaxTokens),
            "max_completion_tokens" => Some(MaxTokensField::MaxCompletionTokens),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            MaxTokensField::MaxTokens => "max_tokens",
            MaxTokensField::MaxCompletionTokens => "max_completion_tokens",
        }
    }
}

/// Session-affinity header format (pi sessionAffinityFormat).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SessionAffinityFormat {
    #[default]
    OpenAi,
    OpenAiNoSession,
    OpenRouter,
}

impl SessionAffinityFormat {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "openai" => Some(Self::OpenAi),
            "openai-nosession" => Some(Self::OpenAiNoSession),
            "openrouter" => Some(Self::OpenRouter),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OpenAi => "openai",
            Self::OpenAiNoSession => "openai-nosession",
            Self::OpenRouter => "openrouter",
        }
    }
}

/// Whether prompt_cache_key is sent (pi promptCacheKeyMode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PromptCacheKeyMode {
    #[default]
    Auto,
    Enabled,
    Disabled,
}

impl PromptCacheKeyMode {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "auto" => Some(Self::Auto),
            "enabled" => Some(Self::Enabled),
            "disabled" => Some(Self::Disabled),
            _ => None,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Enabled => "enabled",
            Self::Disabled => "disabled",
        }
    }
}

/// Wire compatibility switches consumed by oir's request builders.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Compat {
    pub max_tokens_field: MaxTokensField,
    pub supports_developer_role: bool,
    pub supports_reasoning_effort: bool,
    pub supports_usage_in_streaming: bool,
    pub supports_strict_mode: bool,
    pub send_session_affinity_headers: bool,
    pub session_affinity_format: SessionAffinityFormat,
    pub prompt_cache_key_mode: PromptCacheKeyMode,
    pub supports_long_cache_retention: bool,
}

impl Default for Compat {
    fn default() -> Self {
        Compat {
            max_tokens_field: MaxTokensField::MaxTokens,
            supports_developer_role: false,
            supports_reasoning_effort: true,
            supports_usage_in_streaming: true,
            supports_strict_mode: false,
            send_session_affinity_headers: false,
            session_affinity_format: SessionAffinityFormat::OpenAi,
            prompt_cache_key_mode: PromptCacheKeyMode::Auto,
            supports_long_cache_retention: true,
        }
    }
}

/// Model capabilities from config (pi-aligned model fields).
#[derive(Debug, Clone, PartialEq)]
pub struct ModelCaps {
    /// Display name (`name`); falls back to the model id in json results.
    pub name: Option<String>,
    /// Whether reasoning options (effort / thinking) apply.
    pub reasoning: bool,
    /// Accepted effort levels (empty = accept the configured effort as-is).
    pub efforts: Vec<String>,
    pub fast: FastMode,
    /// Service tier for FastMode::ServiceTier ("priority" when empty).
    pub fast_tier: String,
    /// Context window in tokens (`contextWindow`).
    pub context_window: i64,
    /// Max output tokens (`maxTokens`).
    pub max_tokens: u32,
    /// Accepted input modalities (`input`).
    pub input: Vec<InputModality>,
    /// Per-million-token prices (`cost`).
    pub cost: Cost,
    /// Effort -> provider value map (`thinkingLevelMap`).
    pub thinking_level_map: ThinkingLevelMap,
    /// Wire compatibility switches (`compat`).
    pub compat: Compat,
}

impl Default for ModelCaps {
    fn default() -> Self {
        ModelCaps {
            name: None,
            reasoning: false,
            efforts: Vec::new(),
            fast: FastMode::None,
            fast_tier: String::new(),
            context_window: DEFAULT_CONTEXT_WINDOW,
            max_tokens: DEFAULT_MAX_TOKENS,
            input: vec![InputModality::Text],
            cost: Cost::default(),
            thinking_level_map: ThinkingLevelMap::default(),
            compat: Compat::default(),
        }
    }
}

impl ModelCaps {
    /// True when the model declares image input capability.
    pub fn accepts_image(&self) -> bool {
        self.input.contains(&InputModality::Image)
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Compat, Cost, DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS, InputModality, MaxTokensField,
        ModelCaps, PromptCacheKeyMode, SessionAffinityFormat, ThinkingLevelMap,
    };
    use crate::kernel::catalog::FastMode;

    #[test]
    fn catalog_caps_defaults_and_image_capability() {
        let caps = ModelCaps::default();
        assert_eq!(caps.name, None);
        assert!(!caps.reasoning);
        assert_eq!(caps.efforts, [] as [String; 0]);
        assert_eq!(caps.fast, FastMode::None);
        assert_eq!(caps.fast_tier, "");
        assert_eq!(caps.context_window, DEFAULT_CONTEXT_WINDOW);
        assert_eq!(caps.context_window, 128_000);
        assert_eq!(caps.max_tokens, DEFAULT_MAX_TOKENS);
        assert_eq!(caps.max_tokens, 16_384);
        assert_eq!(caps.input, vec![InputModality::Text]);
        assert_eq!(caps.cost, Cost::default());
        assert_eq!(caps.cost.input, 0.0);
        assert_eq!(caps.cost.output, 0.0);
        assert_eq!(caps.cost.cache_read, 0.0);
        assert_eq!(caps.cost.cache_write, 0.0);
        assert!(caps.thinking_level_map.is_empty());
        assert_eq!(caps.thinking_level_map, ThinkingLevelMap::default());
        assert_eq!(caps.compat, Compat::default());
        assert_eq!(caps.compat.max_tokens_field, MaxTokensField::MaxTokens);
        assert!(!caps.compat.supports_developer_role);
        assert!(caps.compat.supports_reasoning_effort);
        assert!(caps.compat.supports_usage_in_streaming);
        assert!(!caps.compat.supports_strict_mode);
        assert!(!caps.compat.send_session_affinity_headers);
        assert_eq!(
            caps.compat.session_affinity_format,
            SessionAffinityFormat::OpenAi
        );
        assert_eq!(SessionAffinityFormat::OpenAi.as_str(), "openai");
        assert_eq!(
            SessionAffinityFormat::parse("openai-nosession"),
            Some(SessionAffinityFormat::OpenAiNoSession)
        );
        assert_eq!(
            SessionAffinityFormat::parse("openrouter"),
            Some(SessionAffinityFormat::OpenRouter)
        );
        assert_eq!(SessionAffinityFormat::parse("bogus"), None);
        assert_eq!(caps.compat.prompt_cache_key_mode, PromptCacheKeyMode::Auto);
        assert_eq!(
            PromptCacheKeyMode::parse("enabled"),
            Some(PromptCacheKeyMode::Enabled)
        );
        assert_eq!(
            PromptCacheKeyMode::parse("disabled"),
            Some(PromptCacheKeyMode::Disabled)
        );
        assert_eq!(PromptCacheKeyMode::parse("bogus"), None);
        assert!(caps.compat.supports_long_cache_retention);
        assert!(!caps.accepts_image(), "default input is text only");

        let mut vision = caps.clone();
        vision.input = vec![InputModality::Text, InputModality::Image];
        assert!(vision.accepts_image());
        assert_eq!(InputModality::parse("image"), Some(InputModality::Image));
        assert_eq!(InputModality::parse("audio"), None);
        assert_eq!(
            MaxTokensField::parse("max_completion_tokens"),
            Some(MaxTokensField::MaxCompletionTokens)
        );
        assert_eq!(MaxTokensField::parse("bogus"), None);
    }
}
