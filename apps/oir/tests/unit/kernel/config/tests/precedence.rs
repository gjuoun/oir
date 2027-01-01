use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, project_config, user_config, write};
use std::fs;
use std::path::Path;
#[test]
fn config_precedence() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("precedence").expect("create tree");
    let none_cli = CliOverrides::default();
    let user = user_config(&home);
    let project = project_config(&cwd);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.cwd, cwd);
    assert_eq!(cfg.model, None);
    assert!(cfg.providers.is_empty());
    assert!(cfg.models.is_empty());
    let db = super::profile_dir(&home).join("oir.db");
    assert_eq!(cfg.db, db);
    assert_eq!(cfg.session, None);
    assert!(!cfg.continue_last);
    {
        let fb = TempDir::new("fallback");
        let fb_home = fb.0.join("home");
        let mut env_fallback = env_with(&fb_home, Path::new(""), Path::new(""));
        env_fallback.insert("XDG_CONFIG_HOME".into(), String::new());
        env_fallback.insert("XDG_DATA_HOME".into(), String::new());
        let cfg = load_with(&cwd, &none_cli, &env_fallback).unwrap();
        let profile = fb_home.join(".oir").join("profile").join("default");
        assert_eq!(cfg.db, profile.join("oir.db"));
        let legacy = fb_home.join(".config").join("oir").join("config.json");
        write(&legacy, r#"{"model": "home-model"}"#);
        let cfg = load_with(&cwd, &none_cli, &env_fallback).unwrap();
        assert_eq!(cfg.model.as_deref(), Some("home-model"));
    }
    let user_body = r#"{"model": "user-model", "providers": {"acme": {"api": "openai-compatible", "base_url": "https://user.example/v1", "api_key": "k"}}, "models": {"user-model": {"provider": "acme"}}, "session": "user-session", "unknown_key": 123}"#;
    write(&user, user_body);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("user-model"));
    let base_url = cfg.resolve_model("user-model").unwrap().base_url;
    assert_eq!(base_url, "https://user.example/v1");
    assert_eq!(cfg.db, db);
    assert_eq!(cfg.session.as_deref(), Some("user-session"));
    write(&user, r#"{"mode": "read-only"}"#);
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("removed") && err.contains("mode"), "{err}");
    write(&user, user_body);
    let project_body =
        r#"{"model": "project-model", "models": {"project-model": {"provider": "acme"}}}"#;
    write(&project, project_body);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("project-model"));
    let url = cfg.resolve_model("user-model").unwrap().base_url;
    assert_eq!(url, "https://user.example/v1");
    let url = cfg.resolve_model("project-model").unwrap().base_url;
    assert_eq!(url, "https://user.example/v1");
    assert_eq!(cfg.session.as_deref(), Some("user-session"));
    let legacy = super::profile_dir(&home).join(concat!("projects", ".json"));
    write(&legacy, "{ not json");
    let mut env_overrides = env.clone();
    env_overrides.insert(concat!("OIR_", "MODEL").into(), "env-model".into());
    let base = concat!("OIR_", "BASE_URL").into();
    env_overrides.insert(base, "https://env.example".into());
    let perm = concat!("OIR_", "PERMISSION_MODE").into();
    env_overrides.insert(perm, "auto".into());
    let cfg = load_with(&cwd, &none_cli, &env_overrides).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("project-model"));
    let url = cfg.resolve_model("project-model").unwrap().base_url;
    assert_eq!(url, "https://user.example/v1");
    let cli = CliOverrides {
        model: Some("cli-model".into()),
        session: Some("cli-session".into()),
        continue_last: true,
        ..CliOverrides::default()
    };
    let cfg = load_with(&cwd, &cli, &env_overrides).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("cli-model"));
    assert_eq!(cfg.session.as_deref(), Some("cli-session"));
    assert!(cfg.continue_last);
    assert_eq!(cfg.db, db);
    let _ = fs::remove_file(&legacy);
    write(&project, "{ not json");
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");
    write(&project, r#"{"permission_mode": "bogus"}"#);
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("permission_mode"), "unexpected error: {err}");
    assert!(err.contains("removed"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");
    write(&project, r#"{"model": 42}"#);
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("model"), "unexpected error: {err}");
    assert!(err.contains(".oir/config.json"), "unexpected error: {err}");
}
