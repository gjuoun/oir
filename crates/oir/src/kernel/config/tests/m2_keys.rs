use std::fs;
use std::path::PathBuf;

use super::super::load::load_with;
use super::super::{CliOverrides, PromptCache};
use super::{TempDir, env_with, write};

#[test]
fn config_m2_keys_parse_and_precedence() {
    let tmp = TempDir::new("m2keys");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();

    // Defaults.
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_steps, 200);
    assert_eq!(cfg.max_tokens, 0);
    assert_eq!(cfg.compact_threshold, 0);
    assert_eq!(cfg.bash_timeout_ms, 120_000);
    assert_eq!(cfg.write_roots, [] as [std::path::PathBuf; 0]);
    assert_eq!(cfg.effort, "high");
    assert!(!cfg.fast);
    assert!(cfg.providers.is_empty());
    assert_eq!(cfg.prompt_cache, PromptCache::FiveMinutes);
    assert_eq!(PromptCache::FiveMinutes.as_str(), "5m");

    // User config sets every key.
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{
                "max_steps": 7, "max_tokens": 1234, "compact_threshold": 999,
                "bash_timeout_ms": 5000,
                "write_roots": ["/tmp/a", "/tmp/b"], "effort": "low",
                "fast": "on", "prompt_cache": "1h",
                "providers": {"openai": {"api": "responses", "base_url": "https://api.openai.com/v1", "api_key": "k1"}, "x": {"api": "anthropic", "base_url": "https://x.example", "api_key_env": "X_KEY"}}
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_steps, 7);
    assert_eq!(cfg.max_tokens, 1234);
    assert_eq!(cfg.compact_threshold, 999);
    assert_eq!(cfg.bash_timeout_ms, 5000);
    assert_eq!(
        cfg.write_roots,
        vec![PathBuf::from("/tmp/a"), PathBuf::from("/tmp/b")]
    );
    assert_eq!(cfg.effort, "low");
    assert!(cfg.fast);
    assert_eq!(cfg.prompt_cache, PromptCache::OneHour);
    assert_eq!(
        cfg.providers["openai"].base_url,
        "https://api.openai.com/v1"
    );
    assert_eq!(
        cfg.providers["x"].api,
        crate::kernel::catalog::WireApi::Anthropic
    );

    // Project config overrides scalars, merges providers, replaces write_roots.
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{
                "max_steps": 9, "effort": "max", "fast": false,
                "prompt_cache": "off",
                "write_roots": ["/tmp/c"],
                "providers": {"x": {"api": "gemini", "base_url": "https://y.example", "api_key": "k2"}, "y": {"api": "openai-compatible", "base_url": "https://z.example", "api_key": "k3"}}
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_steps, 9);
    assert_eq!(cfg.max_tokens, 1234);
    assert_eq!(cfg.effort, "max");
    assert!(!cfg.fast);
    assert_eq!(cfg.prompt_cache, PromptCache::Off);
    assert_eq!(cfg.write_roots, vec![PathBuf::from("/tmp/c")]);
    assert!(
        cfg.providers.contains_key("openai"),
        "providers merge keeps earlier keys"
    );
    assert_eq!(cfg.providers["x"].base_url, "https://y.example");
    assert_eq!(cfg.providers["y"].base_url, "https://z.example");

    // A legacy per-project file file is no longer read (removed layer).
    write(
        &xdg_config.join("oir").join(concat!("projects", ".json")),
        "{ not json",
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 1234);
    assert!(!cfg.fast);
    assert!(cfg.providers.contains_key("openai") && cfg.providers.contains_key("y"));
    let _ = fs::remove_file(xdg_config.join("oir").join(concat!("projects", ".json")));

    // Error diagnostics name file and key (project layer).
    for (body, key) in [
        (r#"{"prompt_cache": "bogus"}"#, "prompt_cache"),
        (r#"{"write_roots": "nope"}"#, "write_roots"),
        (r#"{"providers": []}"#, "providers"),
        (r#"{"max_steps": -1}"#, "max_steps"),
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
    let user = xdg_config.join("oir").join("config.json");
    let project = cwd.join(".oir").join("config.json");

    for (key, body) in [
        ("budget_usd", r#"{"budget_usd": 2.5}"#),
        ("budget_usd", r#"{"budget_usd": "x"}"#),
        ("auto_mode", r#"{"auto_mode": {"model": "reviewer"}}"#),
        ("auto_mode", r#"{"auto_mode": []}"#),
        ("base_url", r#"{"base_url": "http://x"}"#),
    ] {
        // Trusted user layer errors like the removed `db` key.
        write(&user, body);
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "user {body}: {err}");
        assert!(err.contains("removed"), "user {body}: {err}");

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
fn config_compact_threshold() {
    let tmp = TempDir::new("compact-threshold");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let cli = CliOverrides::default();

    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.compact_threshold, 0, "default threshold is unset (0)");

    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{"compact_threshold": 180000}"#,
    );
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.compact_threshold, 180_000, "user config");

    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"compact_threshold": 120000}"#,
    );
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(
        cfg.compact_threshold, 120_000,
        "project config overrides user config"
    );

    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"compact_threshold": 0}"#,
    );
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("compact_threshold"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");

    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"compact_threshold": "big"}"#,
    );
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("compact_threshold"), "unexpected error: {err}");
}
