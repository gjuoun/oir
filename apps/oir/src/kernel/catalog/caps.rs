//! Model capability types (OIR-67): pi-aligned model fields.

use std::collections::BTreeMap;

use super::FastMode;

/// Default context window when `contextWindow` is unset (tokens).
pub const DEFAULT_CONTEXT_WINDOW: i64 = 128_000;
/// Default max output tokens when `maxTokens` is unset.
pub const DEFAULT_MAX_TOKENS: u32 = 16_384;

/// Input modality a model accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum InputModality {
    Text,
    Image,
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
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "snake_case")]
pub enum MaxTokensField {
    #[default]
    MaxTokens,
    MaxCompletionTokens,
}

/// Session-affinity header format (pi sessionAffinityFormat).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum SessionAffinityFormat {
    #[default]
    OpenAi,
    #[strum(serialize = "openai-nosession")]
    OpenAiNoSession,
    OpenRouter,
}

/// Whether prompt_cache_key is sent (pi promptCacheKeyMode).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum PromptCacheKeyMode {
    #[default]
    Auto,
    Enabled,
    Disabled,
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
#[path = "../../../tests/unit/kernel/catalog/caps_inline_tests.rs"]
mod tests;
