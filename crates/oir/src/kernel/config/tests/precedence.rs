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
    assert!(cfg.providers.is_empty());
    assert!(cfg.models.is_empty());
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

    // User config layer (unknown keys ignored; providers/models parsed).
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{
                "model": "user-model",
                "providers": {"magpie": {"api": "openai-compatible", "base_url": "https://user.example/v1", "api_key": "k"}},
                "models": {"user-model": {"provider": "magpie"}},
                "permission_mode": "yolo",
                "session": "user-session",
                "unknown_key": 123
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("user-model"));
    assert_eq!(
        cfg.resolve_model("user-model").unwrap().base_url,
        "https://user.example/v1"
    );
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
                "providers": {"magpie": {"api": "openai-compatible", "base_url": "https://user.example/v1", "api_key": "k"}},
                "models": {"user-model": {"provider": "magpie"}},
                "permission_mode": "yolo",
                "session": "user-session"
            }"#,
    );

    // Project config layer overrides user config key by key; user
    // providers/models survive unless the project layer replaces them.
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{
                "model": "project-model",
                "permission_mode": "readonly",
                "models": {"project-model": {"provider": "magpie"}}
            }"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("project-model"));
    assert_eq!(
        cfg.resolve_model("user-model").unwrap().base_url,
        "https://user.example/v1"
    );
    assert_eq!(
        cfg.resolve_model("project-model").unwrap().base_url,
        "https://user.example/v1"
    );
    assert_eq!(cfg.mode, PermissionMode::ReadOnly);
    assert_eq!(cfg.session.as_deref(), Some("user-session"));

    // Removed layers are ignored: a garbage legacy per-project file and the old
    // legacy model/base-url/permission env vars have no effect.
    write(
        &xdg_config.join("oir").join(concat!("projects", ".json")),
        "{ not json",
    );
    let mut env_overrides = env.clone();
    env_overrides.insert(concat!("OIR_", "MODEL").into(), "env-model".into());
    env_overrides.insert(
        concat!("OIR_", "BASE_URL").into(),
        "https://env.example".into(),
    );
    env_overrides.insert(concat!("OIR_", "PERMISSION_MODE").into(), "auto".into());
    let cfg = load_with(&cwd, &none_cli, &env_overrides).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("project-model"));
    assert_eq!(cfg.mode, PermissionMode::ReadOnly);
    assert_eq!(
        cfg.resolve_model("project-model").unwrap().base_url,
        "https://user.example/v1"
    );

    // CLI flags override config; -m only selects a configured model id.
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
    let _ = fs::remove_file(xdg_config.join("oir").join(concat!("projects", ".json")));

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
}
