use super::super::load::load_with;
use super::super::{CliOverrides, Subagents};
use super::{project_config, write};
use std::fs;
#[test]
fn config_subagent_keys_defaults_and_overrides() {
    let (_tmp, _home, _x, _d, cwd, env) = super::tree("subagents").expect("create tree");
    let none_cli = CliOverrides::default();
    let project = project_config(&cwd);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::On);
    assert_eq!(cfg.subagent_max_parallel, 20);
    write(
        &project,
        r#"{"subagents": true, "subagent_max_parallel": 2}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::On);
    assert_eq!(cfg.subagent_max_parallel, 2);
    let __a0 = r#"{"subagents": "explicit", "subagent_max_parallel": 9}"#;
    write(&project, __a0);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::Explicit);
    assert_eq!(cfg.subagent_max_parallel, 9);
    write(&project, r#"{"subagent_max_depth": 3}"#);
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("subagent_max_depth"), "{err}");
    assert!(err.contains("removed"), "{err}");
    assert!(err.contains("OIR-175"), "{err}");
    write(&project, r#"{"subagents": true}"#);
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.subagents, Subagents::On);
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
        write(&project, body);
        let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
        assert!(err.contains(key), "error for {body} must name {key}: {err}");
    }
}
#[test]
fn config_dir_env_and_db_follow() {
    let (tmp, home, _x, _d, cwd, base_env) = super::tree("config-dir").expect("create tree");
    let none_cli = CliOverrides::default();
    let cfg_dir = tmp.0.join("profile");
    fs::create_dir_all(&cfg_dir).unwrap();
    write(&cfg_dir.join("config.json"), r#"{"model": "dir-model"}"#);
    write(&project_config(&cwd), r#"{"session": "dir-session"}"#);
    write(&super::user_config(&home), r#"{"model": "xdg-model"}"#);
    let mut env = base_env.clone();
    env.insert("OIR_CONFIG_DIR".into(), cfg_dir.display().to_string());
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("dir-model"));
    assert_eq!(cfg.session.as_deref(), Some("dir-session"));
    assert_eq!(cfg.db, cfg_dir.join("oir.db"));
    let __a = !cfg.db.starts_with(tmp.0.join("xdg-data"));
    assert!(__a, "XDG_DATA_HOME must not be used");
    let cfg = load_with(&cwd, &none_cli, &base_env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("xdg-model"));
    assert_eq!(cfg.db, super::user_config(&home).with_file_name("oir.db"));
    let __a0 = "OIR_DB".into();
    env.insert(__a0, tmp.0.join("wrong.db").display().to_string());
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.db, cfg_dir.join("oir.db"));
    let bad_dir = tmp.0.join("bad-db-key");
    fs::create_dir_all(&bad_dir).unwrap();
    write(&bad_dir.join("config.json"), r#"{"db": "/tmp/x.db"}"#);
    let mut env = base_env.clone();
    env.insert("OIR_CONFIG_DIR".into(), bad_dir.display().to_string());
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("db"), "error names the key: {err}");
    assert!(err.contains("OIR-30"), "error explains removal: {err}");
    let mut env = base_env.clone();
    let __a0 = "OIR_CONFIG_DIR".into();
    env.insert(__a0, tmp.0.join("does-not-exist").display().to_string());
    let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
    assert!(err.contains("OIR_CONFIG_DIR"), "error names the var: {err}");
    assert!(err.contains("does not exist"), "error says why: {err}");
}
#[test]
fn config_subagents_cannot_be_disabled() {
    let (_tmp, _home, _x, _d, cwd, env) = super::tree("subagents-no-off").expect("create tree");
    let none_cli = CliOverrides::default();
    let project = project_config(&cwd);
    for body in [r#"{"subagents": false}"#, r#"{"subagents": "off"}"#] {
        write(&project, body);
        let err = load_with(&cwd, &none_cli, &env).unwrap_err().to_string();
        let __a = err.contains("subagents cannot be disabled: remove all agent templates");
        assert!(__a, "{body}: {err}");
    }
}
#[test]
fn config_worker_template_loading() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("subagents-worker").expect("create tree");
    let none_cli = CliOverrides::default();
    let names = |cfg: &crate::kernel::config::Config| {
        cfg.subagent_templates
            .iter()
            .map(|t| t.name.clone())
            .collect::<Vec<String>>()
    };
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(names(&cfg), Vec::<String>::new());
    let global_agents = super::profile_dir(&home).join("agents");
    let project_agents = cwd.join(".oir").join("agents");
    fs::create_dir_all(&global_agents).unwrap();
    fs::create_dir_all(&project_agents).unwrap();
    let global_text = "---\ndescription: global finder\n---\nGlobal body.\n";
    fs::write(global_agents.join("finder.md"), global_text).unwrap();
    let project_text = "---\ndescription: project finder\n---\nProject body.\n";
    fs::write(project_agents.join("finder.md"), project_text).unwrap();
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(names(&cfg), ["finder"]);
    let __g0 = cfg.subagent_templates.iter().find(|t| t.name == "finder");
    let finder = __g0.expect("finder template");
    assert_eq!(finder.description, "project finder");
    assert_eq!(finder.prompt, "Project body.");
}
