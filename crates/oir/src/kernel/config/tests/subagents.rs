use std::fs;

use super::super::load::load_with;
use super::super::{CliOverrides, Subagents};
use super::{TempDir, env_with, write};

#[test]
fn config_subagent_keys_defaults_and_overrides() {
    let tmp = TempDir::new("subagents");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();

    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::On);
    assert_eq!(cfg.subagent_max_parallel, 6);
    assert_eq!(cfg.subagent_max_depth, 1);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"subagents": false, "subagent_max_parallel": 2, "subagent_max_depth": 0}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::Off);
    assert_eq!(cfg.subagent_max_parallel, 2);
    assert_eq!(cfg.subagent_max_depth, 0);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"subagents": "explicit", "subagent_max_parallel": 9, "subagent_max_depth": 3}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::Explicit);
    assert_eq!(cfg.subagent_max_parallel, 9);
    assert_eq!(cfg.subagent_max_depth, 3);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"subagents": true}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::On);
}

#[test]
fn config_subagent_keys_invalid() {
    let tmp = TempDir::new("subagents-invalid");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();
    for (body, key) in [
        (r#"{"subagents": "bogus"}"#, "subagents"),
        (r#"{"subagents": 42}"#, "subagents"),
        (r#"{"subagent_max_parallel": 0}"#, "subagent_max_parallel"),
        (r#"{"subagent_max_parallel": -1}"#, "subagent_max_parallel"),
        (
            r#"{"subagent_max_parallel": "six"}"#,
            "subagent_max_parallel",
        ),
        (r#"{"subagent_max_depth": 300}"#, "subagent_max_depth"),
        (r#"{"subagent_max_depth": "deep"}"#, "subagent_max_depth"),
    ] {
        write(&cwd.join(".oir").join("config.json"), body);
        let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "error for {body} must name {key}: {err}");
    }
}

#[test]
fn config_dir_env_and_db_follow() {
    let tmp = TempDir::new("config-dir");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let base_env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();

    // OIR_CONFIG_DIR set: config.json, projects.json, oir.db all live there,
    // and it wins over the XDG user config.
    let cfg_dir = tmp.0.join("profile");
    fs::create_dir_all(&cfg_dir).unwrap();
    write(&cfg_dir.join("config.json"), r#"{"model": "dir-model"}"#);
    write(
        &cfg_dir.join("projects.json"),
        &serde_json::json!({ cwd.display().to_string(): {"session": "dir-session"} }).to_string(),
    );
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{"model": "xdg-model"}"#,
    );
    let mut env = base_env.clone();
    env.insert("OIR_CONFIG_DIR".into(), cfg_dir.display().to_string());
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("dir-model"));
    assert_eq!(cfg.session.as_deref(), Some("dir-session"));
    assert_eq!(cfg.db, cfg_dir.join("oir.db"));
    assert!(
        !cfg.db.starts_with(&xdg_data),
        "XDG_DATA_HOME must not be used"
    );

    // Not set: db follows the config dir, not XDG_DATA_HOME.
    let cfg = load_with(&cwd, &none_cli, &base_env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("xdg-model"));
    assert_eq!(cfg.db, xdg_config.join("oir").join("oir.db"));

    // OIR_DB is dead: it no longer moves the db.
    let mut env = base_env.clone();
    env.insert("OIR_CONFIG_DIR".into(), cfg_dir.display().to_string());
    env.insert(
        "OIR_DB".into(),
        tmp.0.join("wrong.db").display().to_string(),
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.db, cfg_dir.join("oir.db"));

    // The removed `db` config key is an explicit error (answers Q2).
    let bad_dir = tmp.0.join("bad-db-key");
    fs::create_dir_all(&bad_dir).unwrap();
    write(&bad_dir.join("config.json"), r#"{"db": "/tmp/x.db"}"#);
    let mut env = base_env.clone();
    env.insert("OIR_CONFIG_DIR".into(), bad_dir.display().to_string());
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("db"), "error names the key: {err}");
    assert!(err.contains("OIR-30"), "error explains removal: {err}");

    // OIR_CONFIG_DIR pointing at a missing dir is an explicit error (answers Q3).
    let mut env = base_env.clone();
    env.insert(
        "OIR_CONFIG_DIR".into(),
        tmp.0.join("does-not-exist").display().to_string(),
    );
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("OIR_CONFIG_DIR"), "error names the var: {err}");
    assert!(err.contains("does not exist"), "error says why: {err}");
}
