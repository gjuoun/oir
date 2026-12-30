use std::fs;

use super::super::load::load_with;
use super::super::{CacheRetention, CliOverrides};
use super::{TempDir, env_with, write};

#[test]
fn config_m2_keys_parse_and_precedence() {
    let tmp = TempDir::new("m2keys");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let mut env = env_with(&home, &xdg_config, &xdg_data);
    env.insert("X_KEY".to_owned(), "sk-x".to_owned());
    let none_cli = CliOverrides::default();

    // Defaults.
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

    // User config sets every key.
    write(
        &home
            .join(".oir")
            .join("profile")
            .join("default")
            .join("config.json"),
        r#"{
                "max_tokens": 1234,
                "effort": "low",
                "fast": "on",
                "providers": {"openai": {"api": "responses", "base_url": "https://api.openai.com/v1", "api_key": "k1"}, "x": {"api": "anthropic", "base_url": "https://x.example", "api_key": "${X_KEY}"}}
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 1234);
    assert_eq!(cfg.effort, "low");
    assert!(cfg.fast);
    assert_eq!(cfg.cache_retention, CacheRetention::Short);
    assert_eq!(
        cfg.providers["openai"].base_url,
        "https://api.openai.com/v1"
    );
    assert_eq!(
        cfg.providers["x"].api,
        crate::kernel::catalog::WireApi::Anthropic
    );

    // Project config overrides scalars and merges providers.
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{
                "effort": "max", "fast": false,
                "providers": {"x": {"api": "gemini", "base_url": "https://y.example", "api_key": "k2"}, "y": {"api": "openai-compatible", "base_url": "https://z.example", "api_key": "k3"}}
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 1234);
    assert_eq!(cfg.effort, "max");
    assert!(!cfg.fast);
    assert_eq!(cfg.cache_retention, CacheRetention::Short);
    assert!(
        cfg.providers.contains_key("openai"),
        "providers merge keeps earlier keys"
    );
    assert_eq!(cfg.providers["x"].base_url, "https://y.example");
    assert_eq!(cfg.providers["y"].base_url, "https://z.example");

    // A legacy per-project file file is no longer read (removed layer).
    write(
        &home
            .join(".oir")
            .join("profile")
            .join("default")
            .join(concat!("projects", ".json")),
        "{ not json",
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 1234);
    assert!(!cfg.fast);
    assert!(cfg.providers.contains_key("openai") && cfg.providers.contains_key("y"));
    let _ = fs::remove_file(
        home.join(".oir")
            .join("profile")
            .join("default")
            .join(concat!("projects", ".json")),
    );

    // Error diagnostics name file and key (project layer).
    for (body, key) in [
        (r#"{"prompt_cache": "bogus"}"#, "prompt_cache"),
        (r#"{"write_roots": "nope"}"#, "write_roots"),
        (r#"{"providers": []}"#, "providers"),
    ] {
        write(&cwd.join(".oir").join("config.json"), body);
        let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "error for {body} names {key}: {err}");
        assert!(
            err.contains(".oir/config.json"),
            "error for {body} names file: {err}"
        );
    }
}

#[test]
fn config_bind_removed_keys_rejected() {
    let tmp = TempDir::new("removed-keys");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let cli = CliOverrides::default();
    let user = home
        .join(".oir")
        .join("profile")
        .join("default")
        .join("config.json");
    let project = cwd.join(".oir").join("config.json");

    for (key, body) in [
        ("budget_usd", r#"{"budget_usd": 2.5}"#),
        ("budget_usd", r#"{"budget_usd": "x"}"#),
        ("auto_mode", r#"{"auto_mode": {"model": "reviewer"}}"#),
        ("auto_mode", r#"{"auto_mode": []}"#),
        ("base_url", r#"{"base_url": "http://x"}"#),
        ("prompt_cache", r#"{"prompt_cache": "1h"}"#),
        ("prompt_cache", r#"{"prompt_cache": "5m"}"#),
    ] {
        // Trusted user layer errors like the removed `db` key.
        write(&user, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "user {body}: {err}");
        assert!(err.contains("removed"), "user {body}: {err}");
        if key == "prompt_cache" {
            assert!(err.contains("PI_CACHE_RETENTION"), "user {body}: {err}");
            assert!(err.contains("promptCacheKeyMode"), "user {body}: {err}");
        }

        // Project layer errors too (not silently ignored).
        write(&user, "{}");
        write(&project, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "project {body}: {err}");
        assert!(err.contains(".oir/config.json"), "project {body}: {err}");
        let _ = fs::remove_file(&project);
    }
}

#[test]
fn config_compact_threshold_removed() {
    let tmp = TempDir::new("compact-threshold");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let cli = CliOverrides::default();

    // Without the key the config loads; the threshold is no longer a config field.
    load_with(&cwd, &cli, &env).unwrap();

    // The user config is rejected and the error names the key, OIR-79 and the derivation.
    let user = home
        .join(".oir")
        .join("profile")
        .join("default")
        .join("config.json");
    write(&user, r#"{"compact_threshold": 180000}"#);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("compact_threshold"), "unexpected error: {err}");
    assert!(err.contains("OIR-79"), "unexpected error: {err}");
    assert!(err.contains("contextWindow"), "unexpected error: {err}");
    assert!(err.contains("maxTokens"), "unexpected error: {err}");

    // Any value is rejected, 0 included, and the project config is checked too.
    let _ = fs::remove_file(&user);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"compact_threshold": 0}"#,
    );
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("compact_threshold"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");
}
