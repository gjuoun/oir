use super::load_with_config;
use crate::kernel::catalog::{
    Compat, Cost, DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS, FastMode, InputModality,
    MaxTokensField, PromptCacheKeyMode, SessionAffinityFormat, ThinkingLevelMap,
};
const PROVIDER: &str = r#""providers": {"acme": {"api": "openai-compatible", "base_url": "http://x/v1", "api_key": "k"}}"#;
#[test]
fn config_model_fields_parse_and_defaults() {
    let body = format!(
        r#"{{ {PROVIDER},
  "models": {{
    "plain": {{"provider": "acme", "unknown_model_key": 1}},
    "full": {{ "provider": "acme", "name": "Flash", "reasoning": true, "efforts": ["low", "high"], "fast": "service_tier", "fast_tier": "priority", "contextWindow": 200000, "maxTokens": 512, "input": ["text", "image"], "cost": {{"input": 2, "output": 6, "cacheRead": 0.25, "cacheWrite": 0.5}}, "thinkingLevelMap": {{"low": "low", "medium": "high", "high": null, "xhigh": "max"}}, "compat": {{ "maxTokensField": "max_completion_tokens", "supportsDeveloperRole": true, "supportsReasoningEffort": false, "supportsUsageInStreaming": false, "supportsStrictMode": true, "sendSessionAffinityHeaders": true, "sessionAffinityFormat": "openrouter", "promptCacheKeyMode": "enabled", "supportsLongCacheRetention": false, "unknownCompatKey": 1 }} }}
  }}
}}"#
    );
    let cfg = load_with_config(&body).expect("config loads");
    let plain = &cfg.models["plain"].caps;
    assert_eq!(plain.name, None);
    assert!(plain.reasoning, "reasoning defaults to true");
    assert_eq!(plain.efforts, [] as [String; 0]);
    assert_eq!(plain.fast, FastMode::None);
    assert_eq!(plain.fast_tier, "priority");
    assert_eq!(plain.context_window, DEFAULT_CONTEXT_WINDOW);
    assert_eq!(plain.context_window, 128_000);
    assert_eq!(plain.max_tokens, DEFAULT_MAX_TOKENS);
    assert_eq!(plain.max_tokens, 16_384);
    assert_eq!(plain.input, vec![InputModality::Text]);
    assert!(!plain.accepts_image());
    assert_eq!(plain.cost, Cost::default());
    assert_eq!(plain.thinking_level_map, ThinkingLevelMap::default());
    assert_eq!(plain.compat, Compat::default());
    let full = &cfg.models["full"].caps;
    assert_eq!(full.name.as_deref(), Some("Flash"));
    assert_eq!(full.context_window, 200_000);
    assert_eq!(full.max_tokens, 512);
    assert_eq!(full.input, vec![InputModality::Text, InputModality::Image]);
    assert!(full.accepts_image());
    let cost = Cost {
        input: 2.0,
        output: 6.0,
        cache_read: 0.25,
        cache_write: 0.5,
    };
    assert_eq!(full.cost, cost);
    let map = &full.thinking_level_map;
    let low = Some("low".to_owned());
    assert_eq!(map.get("low"), Some(&low));
    let high = Some("high".to_owned());
    assert_eq!(map.get("medium"), Some(&high));
    assert_eq!(map.get("high"), Some(&None));
    let max = Some("max".to_owned());
    assert_eq!(map.get("xhigh"), Some(&max));
    assert_eq!(map.get("max"), None);
    let compat = &full.compat;
    assert_eq!(compat.max_tokens_field, MaxTokensField::MaxCompletionTokens);
    assert!(compat.supports_developer_role);
    assert!(!compat.supports_reasoning_effort);
    assert!(!compat.supports_usage_in_streaming);
    assert!(compat.supports_strict_mode);
    assert!(compat.send_session_affinity_headers);
    let fmt = compat.session_affinity_format;
    assert_eq!(fmt, SessionAffinityFormat::OpenRouter);
    let mode = compat.prompt_cache_key_mode;
    assert_eq!(mode, PromptCacheKeyMode::Enabled);
    assert!(!compat.supports_long_cache_retention);
}
#[test]
fn config_model_fields_invalid() {
    let cases: &[(&str, &str)] = &[
        (r#""name": """#, "models.m.name"),
        (r#""name": 5"#, "models.m.name"),
        (r#""contextWindow": 0"#, "models.m.contextWindow"),
        (r#""contextWindow": "big""#, "models.m.contextWindow"),
        (r#""maxTokens": 0"#, "models.m.maxTokens"),
        (r#""maxTokens": 4294967296"#, "models.m.maxTokens"),
        (r#""maxTokens": "big""#, "models.m.maxTokens"),
        (r#""input": []"#, "models.m.input"),
        (r#""input": ["audio"]"#, "models.m.input"),
        (r#""input": "text""#, "models.m.input"),
        (r#""cost": []"#, "models.m.cost"),
        (r#""cost": {"input": -1}"#, "models.m.cost.input"),
        (r#""cost": {"output": "x"}"#, "models.m.cost.output"),
        (r#""cost": {"cacheRead": -0.5}"#, "models.m.cost.cacheRead"),
        (r#""thinkingLevelMap": []"#, "models.m.thinkingLevelMap"),
        (
            r#""thinkingLevelMap": {"medium": ""}"#,
            "models.m.thinkingLevelMap.medium",
        ),
        (
            r#""thinkingLevelMap": {"weird": "x"}"#,
            "models.m.thinkingLevelMap",
        ),
        (
            r#""thinkingLevelMap": {"low": 5}"#,
            "models.m.thinkingLevelMap.low",
        ),
        (r#""compat": []"#, "models.m.compat"),
        (
            r#""compat": {"maxTokensField": "max_tokens_x"}"#,
            "models.m.compat.maxTokensField",
        ),
        (
            r#""compat": {"supportsDeveloperRole": "yes"}"#,
            "models.m.compat.supportsDeveloperRole",
        ),
        (
            r#""compat": {"supportsStrictMode": 1}"#,
            "models.m.compat.supportsStrictMode",
        ),
        (
            r#""compat": {"sendSessionAffinityHeaders": "yes"}"#,
            "models.m.compat.sendSessionAffinityHeaders",
        ),
        (
            r#""compat": {"sessionAffinityFormat": "bogus"}"#,
            "models.m.compat.sessionAffinityFormat",
        ),
        (
            r#""compat": {"sessionAffinityFormat": 5}"#,
            "models.m.compat.sessionAffinityFormat",
        ),
        (
            r#""compat": {"promptCacheKeyMode": "bogus"}"#,
            "models.m.compat.promptCacheKeyMode",
        ),
        (
            r#""compat": {"promptCacheKeyMode": true}"#,
            "models.m.compat.promptCacheKeyMode",
        ),
        (
            r#""compat": {"supportsLongCacheRetention": "yes"}"#,
            "models.m.compat.supportsLongCacheRetention",
        ),
    ];
    for (field, needle) in cases {
        let body = format!(r#"{{{PROVIDER}, "models": {{"m": {{"provider": "acme", {field}}}}}}}"#);
        let err = load_with_config(&body).expect_err(field);
        assert!(err.contains(needle), "field {field}: {err}");
        let names_file = err.contains("config.json");
        assert!(names_file, "field {field} names file: {err}");
    }
}
