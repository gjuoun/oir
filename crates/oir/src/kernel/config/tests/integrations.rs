use std::collections::BTreeMap;
use std::fs;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, write};
use crate::kernel::hooks::{HookEvent, HookSpec};

#[test]
fn mcp_config_loads_config_and_project_dirs() {
    let tmp = TempDir::new("mcp");
    let cfg_dir = tmp.0.join("cfgdir");
    fs::create_dir_all(&cfg_dir).unwrap();
    let cwd = tmp.0.join("proj");
    fs::create_dir_all(cwd.join(".oir")).unwrap();
    let env = BTreeMap::from([("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string())]);
    let cli = CliOverrides::default();

    // Missing mcp.json files -> no servers.
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.mcp_servers, []);

    write(
        &cfg_dir.join("mcp.json"),
        r#"{"servers":{"user":{"command":"u","args":["-x"]}}}"#,
    );
    write(
        &cwd.join(".oir").join("mcp.json"),
        r#"{"mcpServers":{"proj":{"url":"https://example.com/mcp"}}}"#,
    );
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    let names: Vec<&str> = cfg.mcp_servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, vec!["user", "proj"], "{:?}", cfg.mcp_servers);

    // A bad project mcp.json is a hard error naming the file.
    write(&cwd.join(".oir").join("mcp.json"), "{not json");
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("mcp.json"), "{err}");

    // A bad server definition names the server and the file.
    write(
        &cwd.join(".oir").join("mcp.json"),
        r#"{"servers":{"bad_name":{"command":"x"}}}"#,
    );
    let err = load_with(&cwd, &cli, &env).unwrap_err().to_string();
    assert!(err.contains("bad_name"), "{err}");
    assert!(err.contains("mcp.json"), "{err}");
}

#[test]
fn hooks_config_parses_string_and_object_forms() {
    let tmp = TempDir::new("hooks-forms");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{
                "hooks": {
                    "session_start": [
                        "echo hi",
                        {"command": "cat", "matcher": "write", "timeout_ms": 1500}
                    ],
                    "before_tool": [{"command": "run"}],
                    "after_tool": [{"command": "x", "timeout_ms": 99999999}],
                    "stop": [{"command": "y", "timeout_ms": 10}]
                }
            }"#,
    );
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    let of = |event: HookEvent| -> Vec<&HookSpec> {
        cfg.hooks.iter().filter(|h| h.event == event).collect()
    };
    let starts = of(HookEvent::SessionStart);
    assert_eq!(starts.len(), 2, "{starts:?}");
    assert_eq!(starts[0].command, "echo hi");
    assert_eq!(starts[0].matcher, "");
    assert_eq!(starts[0].timeout_ms, 60_000);
    assert!(starts[0].trusted);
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
    let tmp = TempDir::new("hooks-errors");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let config_path = xdg_config.join("oir").join("config.json");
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
fn hooks_config_accumulates_layers_with_trusted() {
    let tmp = TempDir::new("hooks-layers");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    write(
        &xdg_config.join("oir").join("config.json"),
        r#"{"hooks": {"stop": ["user-cmd"]}}"#,
    );
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"hooks": {"stop": ["project-cmd"]}}"#,
    );
    write(
        &xdg_config.join("oir").join("projects.json"),
        &serde_json::json!({ cwd.display().to_string(): {"hooks": {"stop": ["projects-cmd"]}} })
            .to_string(),
    );
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    let stops: Vec<(&str, bool)> = cfg
        .hooks
        .iter()
        .filter(|h| h.event == HookEvent::Stop)
        .map(|h| (h.command.as_str(), h.trusted))
        .collect();
    assert_eq!(
        stops,
        vec![
            ("user-cmd", true),
            ("project-cmd", false),
            ("projects-cmd", true)
        ]
    );
}
