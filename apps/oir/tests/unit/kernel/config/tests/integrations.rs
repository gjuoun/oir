use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, project_config, user_config, write};
use crate::kernel::hooks::{HookEvent, HookSpec};
use std::collections::BTreeMap;
use std::fs;
#[test]
fn mcp_config_loads_config_and_project_dirs() {
    let tmp = TempDir::new("mcp");
    let cfg_dir = tmp.0.join("cfgdir");
    fs::create_dir_all(&cfg_dir).unwrap();
    let cwd = tmp.0.join("proj");
    fs::create_dir_all(cwd.join(".oir")).unwrap();
    let env = BTreeMap::from([("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string())]);
    let cli = CliOverrides::default();
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.mcp_servers, []);
    let __a0 = r#"{"mcp":{"servers":{"user":{"url":"https://user.example/mcp"}}}}"#;
    write(&cfg_dir.join("config.json"), __a0);
    let __a0 = r#"{"mcp":{"mcpServers":{"proj":{"url":"https://example.com/mcp"}}}}"#;
    write(&project_config(&cwd), __a0);
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    let names: Vec<&str> = cfg.mcp_servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["user", "proj"], "{:?}", cfg.mcp_servers);
    write(&cfg_dir.join(concat!("mcp", ".json")), "{not json");
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.mcp_servers.len(), 2);
    let __a0 = &project_config(&cwd);
    write(__a0, r#"{"mcp":{"servers":{"bad_name":{"command":"x"}}}}"#);
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("bad_name"), "{err}");
    assert!(err.contains("mcp"), "{err}");
    assert!(err.contains(".oir/config.json"), "{err}");
}
#[test]
fn hooks_config_parses_string_and_object_forms() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("hooks-forms").expect("create tree");
    let body = r#"{"hooks": {
        "session_start": ["echo hi", {"command": "cat", "matcher": "write", "timeout_ms": 1500}],
        "before_tool": [{"command": "run"}],
        "after_tool": [{"command": "x", "timeout_ms": 99999999}],
        "stop": [{"command": "y", "timeout_ms": 10}]
    }}"#;
    write(&user_config(&home), body);
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    let of = |event: HookEvent| -> Vec<&HookSpec> {
        cfg.hooks.iter().filter(|h| h.event == event).collect()
    };
    let starts = of(HookEvent::SessionStart);
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[0].command, "echo hi");
    assert_eq!(starts[0].matcher, "");
    assert_eq!(starts[0].timeout_ms, 60_000);
    assert_eq!(starts[1].command, "cat");
    assert_eq!(starts[1].matcher, "write");
    assert_eq!(starts[1].timeout_ms, 1_500);
    let before = of(HookEvent::BeforeTool);
    assert_eq!(before.len(), 1);
    assert_eq!(before[0].command, "run");
    assert_eq!(before[0].matcher, "");
    assert_eq!(before[0].timeout_ms, 60_000);
    assert_eq!(of(HookEvent::AfterTool)[0].timeout_ms, 1_800_000);
    assert_eq!(of(HookEvent::Stop)[0].timeout_ms, 1_000);
}
#[test]
fn hooks_config_rejects_bad_values() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("hooks-errors").expect("create tree");
    let config_path = user_config(&home);
    let cases = [
        (r#"{"hooks": ["x"]}"#, "hooks"),
        (r#"{"hooks": {"nope": ["x"]}}"#, "nope"),
        (r#"{"hooks": {"stop": "x"}}"#, "hooks.stop"),
        (r#"{"hooks": {"stop": [{"matcher": "write"}]}}"#, "command"),
        (r#"{"hooks": {"stop": [""]}}"#, "command"),
        (r#"{"hooks": {"stop": [{}]}}"#, "command"),
        (r#"{"hooks": {"stop": [42]}}"#, "hooks.stop"),
    ];
    for (body, needle) in cases {
        write(&config_path, body);
        let err = load_with(&cwd, &CliOverrides::default(), &env)
            .unwrap_err()
            .to_string();
        assert!(err.contains(needle), "body {body}: {err}");
    }
}
#[test]
fn hooks_config_accumulates_layers_in_order() {
    let (_tmp, home, _x, _d, cwd, env) = super::tree("hooks-layers").expect("create tree");
    write(&user_config(&home), r#"{"hooks": {"stop": ["user-cmd"]}}"#);
    write(
        &project_config(&cwd),
        r#"{"hooks": {"stop": ["project-cmd"]}}"#,
    );
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    let __g0 = cfg.hooks.iter().filter(|h| h.event == HookEvent::Stop);
    let stops: Vec<&str> = __g0.map(|h| h.command.as_str()).collect();
    assert_eq!(stops, vec!["user-cmd", "project-cmd"]);
}
