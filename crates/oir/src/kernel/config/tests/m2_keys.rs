use std::fs;
use std::path::PathBuf;

use serde_json::Value;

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
    assert_eq!(cfg.compact_threshold, 400_000);
    assert_eq!(cfg.bash_timeout_ms, 120_000);
    assert_eq!(cfg.write_roots, [] as [std::path::PathBuf; 0]);
    assert_eq!(cfg.effort, "high");
    assert!(!cfg.fast);
    assert_eq!(cfg.providers, None);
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
                "providers": {"openai": {"k": 1}, "x": 1}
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
    let providers = cfg.providers.as_ref().expect("providers");
    assert_eq!(
        providers
            .get("openai")
            .and_then(Value::as_object)
            .and_then(|o| o.get("k")),
        Some(&serde_json::json!(1))
    );

    // Project config overrides scalars, merges providers, replaces write_roots.
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{
                "max_steps": 9, "effort": "max", "fast": false,
                "prompt_cache": "off",
                "write_roots": ["/tmp/c"],
                "providers": {"x": 2, "y": 3}
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_steps, 9);
    assert_eq!(cfg.max_tokens, 1234);
    assert_eq!(cfg.effort, "max");
    assert!(!cfg.fast);
    assert_eq!(cfg.prompt_cache, PromptCache::Off);
    assert_eq!(cfg.write_roots, vec![PathBuf::from("/tmp/c")]);
    let providers = cfg.providers.as_ref().expect("providers");
    assert!(
        providers.contains_key("openai"),
        "providers merge keeps earlier keys: {providers:?}"
    );
    assert_eq!(providers.get("x"), Some(&serde_json::json!(2)));
    assert_eq!(providers.get("y"), Some(&serde_json::json!(3)));

    // projects.json entry: overrides, providers merge.
    let mut projects = serde_json::Map::new();
    projects.insert(
        cwd.display().to_string(),
        serde_json::json!({
            "max_tokens": 555, "fast": "true",
            "providers": {"z": 4}
        }),
    );
    write(
        &xdg_config.join("oir").join("projects.json"),
        &serde_json::Value::Object(projects).to_string(),
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.max_tokens, 555);
    assert!(cfg.fast);
    let providers = cfg.providers.as_ref().expect("providers");
    assert!(providers.contains_key("openai") && providers.contains_key("z"));

    // Error diagnostics name file and key (project layer).
    let _ = fs::remove_file(xdg_config.join("oir").join("projects.json"));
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
    let projects = xdg_config.join("oir").join("projects.json");

    for (key, body) in [
        ("budget_usd", r#"{"budget_usd": 2.5}"#),
        ("budget_usd", r#"{"budget_usd": "x"}"#),
        ("auto_mode", r#"{"auto_mode": {"model": "reviewer"}}"#),
        ("auto_mode", r#"{"auto_mode": []}"#),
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

        // projects.json entry errors too.
        let mut map = serde_json::Map::new();
        map.insert(
            cwd.display().to_string(),
            serde_json::from_str(body).expect("json fixture"),
        );
        write(&projects, &serde_json::Value::Object(map).to_string());
        let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "projects.json {body}: {err}");
        assert!(err.contains("removed"), "projects.json {body}: {err}");
        let _ = fs::remove_file(&projects);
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
    assert_eq!(cfg.compact_threshold, 400_000, "default threshold");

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
