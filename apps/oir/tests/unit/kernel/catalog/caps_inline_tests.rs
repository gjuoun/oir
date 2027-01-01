use super::{
    Compat, Cost, DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS, InputModality, MaxTokensField,
    ModelCaps, PromptCacheKeyMode, SessionAffinityFormat, ThinkingLevelMap,
};
use crate::NamedEnum;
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
    let compat = &caps.compat;
    assert_eq!(compat.max_tokens_field, MaxTokensField::MaxTokens);
    assert!(!compat.supports_developer_role);
    assert!(compat.supports_reasoning_effort);
    assert!(compat.supports_usage_in_streaming);
    assert!(!compat.supports_strict_mode);
    assert!(!compat.send_session_affinity_headers);
    let __a = &compat.session_affinity_format;
    let __b = &SessionAffinityFormat::OpenAi;
    assert_eq!(__a, __b);
    assert_eq!(SessionAffinityFormat::OpenAi.as_str(), "openai");
    for (input, expected) in [
        (
            "openai-nosession",
            Some(SessionAffinityFormat::OpenAiNoSession),
        ),
        ("openrouter", Some(SessionAffinityFormat::OpenRouter)),
        ("bogus", None),
    ] {
        assert_eq!(SessionAffinityFormat::parse(input), expected, "{input}");
    }
    assert_eq!(compat.prompt_cache_key_mode, PromptCacheKeyMode::Auto);
    for (input, expected) in [
        ("enabled", Some(PromptCacheKeyMode::Enabled)),
        ("disabled", Some(PromptCacheKeyMode::Disabled)),
        ("bogus", None),
    ] {
        assert_eq!(PromptCacheKeyMode::parse(input), expected, "{input}");
    }
    assert!(compat.supports_long_cache_retention);
    assert!(!caps.accepts_image(), "default input is text only");
    let mut vision = caps.clone();
    vision.input = vec![InputModality::Text, InputModality::Image];
    assert!(vision.accepts_image());
    for (input, expected) in [("image", Some(InputModality::Image)), ("audio", None)] {
        assert_eq!(InputModality::parse(input), expected, "{input}");
    }
    let __a = MaxTokensField::parse("max_completion_tokens");
    assert_eq!(__a, Some(MaxTokensField::MaxCompletionTokens));
    assert_eq!(MaxTokensField::parse("bogus"), None);
}
