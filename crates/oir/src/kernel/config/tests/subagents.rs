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
    assert_eq!(cfg.subagent_max_parallel, 20);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"subagents": true, "subagent_max_parallel": 2}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::On);
    assert_eq!(cfg.subagent_max_parallel, 2);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"subagents": "explicit", "subagent_max_parallel": 9}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::Explicit);
    assert_eq!(cfg.subagent_max_parallel, 9);
    // The removed subagent_max_depth key is an explicit error (OIR-175).
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"subagent_max_depth": 3}"#,
    );
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("subagent_max_depth"), "{err}");
    assert!(err.contains("removed"), "{err}");
    assert!(err.contains("OIR-175"), "{err}");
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

    // OIR_CONFIG_DIR set: config.json and oir.db live there, and it
    // wins over the XDG user config.
    let cfg_dir = tmp.0.join("profile");
    fs::create_dir_all(&cfg_dir).unwrap();
    write(&cfg_dir.join("config.json"), r#"{"model": "dir-model"}"#);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"session": "dir-session"}"#,
    );
    write(
        &home
            .join(".oir")
            .join("profile")
            .join("default")
            .join("config.json"),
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
    assert_eq!(
        cfg.db,
        home.join(".oir")
            .join("profile")
            .join("default")
            .join("oir.db")
    );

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

#[test]
fn config_subagents_cannot_be_disabled() {
    let tmp = TempDir::new("subagents-no-off");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();
    for body in [r#"{"subagents": false}"#, r#"{"subagents": "off"}"#] {
        write(&cwd.join(".oir").join("config.json"), body);
        let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
        assert!(
            err.contains("subagents cannot be disabled: remove all agent templates"),
            "{body}: {err}"
        );
    }
}

#[test]
fn config_worker_template_loading() {
    let tmp = TempDir::new("subagents-worker");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();
    let names = |cfg: &crate::kernel::config::Config| {
        cfg.subagent_templates
            .iter()
            .map(|t| t.name.clone())
            .collect::<Vec<String>>()
    };

    // Defaults: no templates (there is no built-in template).
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(names(&cfg), Vec::<String>::new());

    // Global and project templates load; project wins on a name clash.
    let global_agents = home
        .join(".oir")
        .join("profile")
        .join("default")
        .join("agents");
    let project_agents = cwd.join(".oir").join("agents");
    fs::create_dir_all(&global_agents).unwrap();
    fs::create_dir_all(&project_agents).unwrap();
    fs::write(
        global_agents.join("finder.md"),
        "---
description: global finder
---
Global body.
",
    )
    .unwrap();
    fs::write(
        project_agents.join("finder.md"),
        "---
description: project finder
---
Project body.
",
    )
    .unwrap();
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(names(&cfg), ["finder"]);
    let finder = cfg
        .subagent_templates
        .iter()
        .find(|t| t.name == "finder")
        .expect("finder template");
    assert_eq!(finder.description, "project finder");
    assert_eq!(finder.prompt, "Project body.");
}
