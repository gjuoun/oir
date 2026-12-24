use std::fs;
use std::path::Path;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, write};
use crate::kernel::types::PermissionMode;

#[test]
fn config_precedence() {
    let tmp = TempDir::new("precedence");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();

    // Defaults when no config files exist.
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.cwd, cwd);
    assert_eq!(cfg.model, None);
    assert_eq!(cfg.base_url, None);
    assert_eq!(cfg.db, xdg_config.join("oir").join("oir.db"));
    assert_eq!(cfg.mode, PermissionMode::Ask);
    assert_eq!(cfg.session, None);
    assert!(!cfg.continue_last);

    // Empty XDG vars fall back to HOME.
    {
        let fb = TempDir::new("fallback");
        let fb_home = fb.0.join("home");
        let mut env_fallback = env_with(&fb_home, Path::new(""), Path::new(""));
        env_fallback.insert("XDG_CONFIG_HOME".into(), String::new());
        env_fallback.insert("XDG_DATA_HOME".into(), String::new());
        let cfg = load_with(&cwd, &none_cli, &env_fallback).unwrap();
        assert_eq!(cfg.db, fb_home.join(".config").join("oir").join("oir.db"));
        write(
            &fb_home.join(".config").join("oir").join("config.json"),
            r#"{"model": "home-model"}"#,
        );
        let cfg = load_with(&cwd, &none_cli, &env_fallback).unwrap();
        assert_eq!(cfg.model.as_deref(), Some("home-model"));
    }

    // User config layer (unknown keys ignored).
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{
                "model": "user-model",
                "base_url": "https://user.example",
                "permission_mode": "yolo",
                "session": "user-session",
                "unknown_key": 123
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("user-model"));
    assert_eq!(cfg.base_url.as_deref(), Some("https://user.example"));
    assert_eq!(cfg.db, xdg_config.join("oir").join("oir.db"));
    assert_eq!(cfg.mode, PermissionMode::Yolo);
    assert_eq!(cfg.session.as_deref(), Some("user-session"));

    // "mode" is accepted as an alias for "permission_mode".
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{"mode": "read-only"}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.mode, PermissionMode::ReadOnly);
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{
                "model": "user-model",
                "base_url": "https://user.example",
                "permission_mode": "yolo",
                "session": "user-session"
            }"#,
    );

    // Project config layer overrides user config key by key.
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{
                "model": "project-model",
                "permission_mode": "readonly"
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("project-model"));
    assert_eq!(cfg.base_url.as_deref(), Some("https://user.example"));
    assert_eq!(cfg.mode, PermissionMode::ReadOnly);
    assert_eq!(cfg.session.as_deref(), Some("user-session"));

    // projects.json entry keyed by cwd overrides project config.
    let other_cwd = tmp.0.join("other");
    let third_cwd = tmp.0.join("third");
    let mut projects = serde_json::Map::new();
    projects.insert(
        cwd.display().to_string(),
        serde_json::json!({
            "model": "projects-model",
            "session": "projects-session",
            "permission_mode": "auto"
        }),
    );
    projects.insert(
        other_cwd.display().to_string(),
        serde_json::json!({
            "model": "other-model",
            "mode": "yolo"
        }),
    );
    write(
        &xdg_config.join("oir").join("projects.json"),
        &serde_json::Value::Object(projects).to_string(),
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("projects-model"));
    assert_eq!(cfg.session.as_deref(), Some("projects-session"));
    assert_eq!(cfg.mode, PermissionMode::Auto);
    assert_eq!(cfg.base_url.as_deref(), Some("https://user.example"));
    // Another cwd's entry does not leak.
    let other_cfg = load_with(&other_cwd, &none_cli, &env).unwrap();
    assert_eq!(other_cfg.model.as_deref(), Some("other-model"));
    assert_eq!(other_cfg.mode, PermissionMode::Yolo);
    // A cwd with no projects.json entry keeps user/project config.
    let cfg = load_with(&third_cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("user-model"));
    assert_eq!(cfg.mode, PermissionMode::Yolo);

    // Env layer overrides projects.json; non-empty values only.
    let mut env_overrides = env.clone();
    env_overrides.insert("OIR_MODEL".into(), "env-model".into());
    env_overrides.insert("OIR_BASE_URL".into(), "https://env.example".into());
    env_overrides.insert("OIR_PERMISSION_MODE".into(), "yolo".into());
    let cfg = load_with(&cwd, &none_cli, &env_overrides).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("env-model"));
    assert_eq!(cfg.base_url.as_deref(), Some("https://env.example"));
    assert_eq!(cfg.db, xdg_config.join("oir").join("oir.db"));
    assert_eq!(cfg.mode, PermissionMode::Yolo);
    let mut env_empty = env_overrides.clone();
    for key in ["OIR_MODEL", "OIR_BASE_URL", "OIR_PERMISSION_MODE"] {
        env_empty.insert(key.into(), String::new());
    }
    let cfg = load_with(&cwd, &none_cli, &env_empty).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("projects-model"));
    assert_eq!(cfg.base_url.as_deref(), Some("https://user.example"));
    assert_eq!(cfg.db, xdg_config.join("oir").join("oir.db"));
    assert_eq!(cfg.mode, PermissionMode::Auto);

    // CLI flags override env.
    let cli = CliOverrides {
        model: Some("cli-model".into()),
        session: Some("cli-session".into()),
        continue_last: true,
        mode: Some(PermissionMode::Ask),
        ..CliOverrides::default()
    };
    let cfg = load_with(&cwd, &cli, &env_overrides).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("cli-model"));
    assert_eq!(cfg.session.as_deref(), Some("cli-session"));
    assert!(cfg.continue_last);
    assert_eq!(cfg.db, xdg_config.join("oir").join("oir.db"));
    assert_eq!(cfg.mode, PermissionMode::Ask);

    // Invalid JSON names the file.
    write(&cwd.join(".oir").join("config.json"), "{ not json");
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");

    // Unknown permission mode names the file and the key.
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"permission_mode": "bogus"}"#,
    );
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("permission_mode"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");

    // Type error names the file and the key.
    write(&cwd.join(".oir").join("config.json"), r#"{"model": 42}"#);
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("model"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");

    // Invalid projects.json names the file.
    write(&cwd.join(".oir").join("config.json"), "{}");
    write(&xdg_config.join("oir").join("projects.json"), "{ not json");
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("projects.json"), "unexpected error: {err}");
}
