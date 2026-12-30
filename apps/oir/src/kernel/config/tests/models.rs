use std::fs;

use super::super::{CliOverrides, load::load_with};
use super::{TempDir, env_with, write};
use crate::kernel::catalog::{
    Compat, Cost, DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS, FastMode, InputModality,
    MaxTokensField, PromptCacheKeyMode, SessionAffinityFormat, ThinkingLevelMap,
};

fn load_with_config(body: &str) -> Result<super::super::Config, String> {
    let tmp = TempDir::new("models");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    write(
        &home
            .join(".oir")
            .join("profile")
            .join("default")
            .join("config.json"),
        body,
    );
    load_with(&cwd, &CliOverrides::default(), &env).map_err(|e| e.to_string())
}

const PROVIDER: &str = r#""providers": {"acme": {"api": "openai-compatible", "base_url": "http://x/v1", "api_key": "k"}}"#;

#[test]
fn config_model_fields_parse_and_defaults() {
    let body = format!(
        r#"{{
  {PROVIDER},
  "models": {{
    "plain": {{"provider": "acme", "unknown_model_key": 1}},
    "full": {{
      "provider": "acme",
      "name": "Flash",
      "reasoning": true,
      "efforts": ["low", "high"],
      "fast": "service_tier",
      "fast_tier": "priority",
      "contextWindow": 200000,
      "maxTokens": 512,
      "input": ["text", "image"],
      "cost": {{"input": 2, "output": 6, "cacheRead": 0.25, "cacheWrite": 0.5}},
      "thinkingLevelMap": {{"low": "low", "medium": "high", "high": null, "xhigh": "max"}},
      "compat": {{
        "maxTokensField": "max_completion_tokens",
        "supportsDeveloperRole": true,
        "supportsReasoningEffort": false,
        "supportsUsageInStreaming": false,
        "supportsStrictMode": true,
        "sendSessionAffinityHeaders": true,
        "sessionAffinityFormat": "openrouter",
        "promptCacheKeyMode": "enabled",
        "supportsLongCacheRetention": false,
        "unknownCompatKey": 1
      }}
    }}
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
    assert_eq!(
        full.cost,
        Cost {
            input: 2.0,
            output: 6.0,
            cache_read: 0.25,
            cache_write: 0.5,
        }
    );
    assert_eq!(
        full.thinking_level_map.get("low"),
        Some(&Some("low".to_owned()))
    );
    assert_eq!(
        full.thinking_level_map.get("medium"),
        Some(&Some("high".to_owned()))
    );
    assert_eq!(full.thinking_level_map.get("high"), Some(&None));
    assert_eq!(
        full.thinking_level_map.get("xhigh"),
        Some(&Some("max".to_owned()))
    );
    assert_eq!(full.thinking_level_map.get("max"), None);
    assert_eq!(
        full.compat.max_tokens_field,
        MaxTokensField::MaxCompletionTokens
    );
    assert!(full.compat.supports_developer_role);
    assert!(!full.compat.supports_reasoning_effort);
    assert!(!full.compat.supports_usage_in_streaming);
    assert!(full.compat.supports_strict_mode);
    assert!(full.compat.send_session_affinity_headers);
    assert_eq!(
        full.compat.session_affinity_format,
        SessionAffinityFormat::OpenRouter
    );
    assert_eq!(
        full.compat.prompt_cache_key_mode,
        PromptCacheKeyMode::Enabled
    );
    assert!(!full.compat.supports_long_cache_retention);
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
        assert!(
            err.contains("config.json"),
            "field {field} names file: {err}"
        );
    }
}
