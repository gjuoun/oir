use super::super::load::load_with;
use super::super::{CacheRetention, CliOverrides};
use super::{project_config, user_config, write};
use crate::NamedEnum;
use std::fs;
#[test]
fn config_m2_keys_parse_and_precedence() {
    let (_tmp, home, _x, _d, cwd, mut env) = super::tree("m2keys").expect("create tree");
    env.insert("X_KEY".to_owned(), "test-key-x".to_owned());
    let none_cli = CliOverrides::default();
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 0);
    assert_eq!(cfg.effort, "high");
    assert!(!cfg.fast);
    assert!(cfg.providers.is_empty());
    assert_eq!(cfg.cache_retention, CacheRetention::Short);
    assert_eq!(CacheRetention::Short.as_str(), "short");
    let mut long_env = env.clone();
    long_env.insert("PI_CACHE_RETENTION".to_owned(), "long".to_owned());
    let cfg = load_with(&cwd, &none_cli, &long_env).unwrap();
    assert_eq!(cfg.cache_retention, CacheRetention::Long);
    let user = user_config(&home);
    let body = r#"{"max_tokens": 1234, "effort": "low", "fast": "on", "providers": {"openai": {"api": "responses", "base_url": "https://api.openai.com/v1", "api_key": "k1"}, "x": {"api": "anthropic", "base_url": "https://x.example", "api_key": "${X_KEY}"}}}"#;
    write(&user, body);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 1234);
    assert_eq!(cfg.effort, "low");
    assert!(cfg.fast);
    assert_eq!(cfg.cache_retention, CacheRetention::Short);
    let __a = &cfg.providers["openai"].base_url;
    let __b = &"https://api.openai.com/v1";
    assert_eq!(__a, __b);
    let __a = &cfg.providers["x"].api;
    let __b = &crate::kernel::catalog::WireApi::Anthropic;
    assert_eq!(__a, __b);
    let project = project_config(&cwd);
    let body = r#"{"effort": "max", "fast": false, "providers": {"x": {"api": "gemini", "base_url": "https://y.example", "api_key": "k2"}, "y": {"api": "openai-compatible", "base_url": "https://z.example", "api_key": "k3"}}}"#;
    write(&project, body);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 1234);
    assert_eq!(cfg.effort, "max");
    assert!(!cfg.fast);
    assert_eq!(cfg.cache_retention, CacheRetention::Short);
    let __a = cfg.providers.contains_key("openai");
    assert!(__a, "providers merge keeps earlier keys");
    assert_eq!(cfg.providers["x"].base_url, "https://y.example");
    assert_eq!(cfg.providers["y"].base_url, "https://z.example");
    let __a0 = &user_config(&home).with_file_name(concat!("projects", ".json"));
    write(__a0, "{ not json");
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 1234);
    assert!(!cfg.fast);
    assert!(cfg.providers.contains_key("openai") && cfg.providers.contains_key("y"));
    let _ = fs::remove_file(user_config(&home).with_file_name(concat!("projects", ".json")));
    for (body, key) in [
        (r#"{"prompt_cache": "bogus"}"#, "prompt_cache"),
        (r#"{"write_roots": "nope"}"#, "write_roots"),
        (r#"{"providers": []}"#, "providers"),
    ] {
        write(&project, body);
        let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "error for {body} names {key}: {err}");
        let __a = err.contains(".oir/config.json");
        assert!(__a, "error for {body} names file: {err}");
    }
}
#[test]
fn config_bind_removed_keys_rejected() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("removed-keys").expect("create tree");
    let cli = CliOverrides::default();
    let user = user_config(&home);
    let project = project_config(&cwd);
    for (key, body) in [
        ("budget_usd", r#"{"budget_usd": 2.5}"#),
        ("budget_usd", r#"{"budget_usd": "x"}"#),
        ("auto_mode", r#"{"auto_mode": {"model": "reviewer"}}"#),
        ("auto_mode", r#"{"auto_mode": []}"#),
        ("base_url", r#"{"base_url": "http://x"}"#),
        ("prompt_cache", r#"{"prompt_cache": "1h"}"#),
        ("prompt_cache", r#"{"prompt_cache": "5m"}"#),
    ] {
        write(&user, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "user {body}: {err}");
        assert!(err.contains("removed"), "user {body}: {err}");
        if key == "prompt_cache" {
            assert!(err.contains("PI_CACHE_RETENTION"), "user {body}: {err}");
            assert!(err.contains("promptCacheKeyMode"), "user {body}: {err}");
        }
        write(&user, "{}");
        write(&project, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "project {body}: {err}");
        assert!(err.contains(".oir/config.json"), "project {body}: {err}");
        let _ = fs::remove_file(&project);
    }
}
