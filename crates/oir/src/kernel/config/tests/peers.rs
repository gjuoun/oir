//! Peer template/config tests (M1): strict parse, non-fatal load
//! errors scoped to the peer surface, project-over-global override,
//! and the peer_max_parallel config key.

use std::fs;

use super::super::CliOverrides;
use super::super::load::load_with;
use super::{TempDir, env_with, write};
use crate::kernel::peer::parse_peer_template;

const AGY: &str = "---\ntype: acp\ncommand: [\"agy\", \"acp\", \"--dangerously-skip-permissions\"]\nmodel: gemini-helium-low\ndescription: agy via ACP\nenv: {SOME_FLAG: \"1\"}\n---\nyou are a reviewer\n";

#[test]
fn peer_template_parses_valid_agy() {
    let t = parse_peer_template("agy", AGY).unwrap();
    assert_eq!(t.kind.as_str(), "acp");
    assert_eq!(
        t.command,
        vec!["agy", "acp", "--dangerously-skip-permissions"]
    );
    assert_eq!(t.model.as_deref(), Some("gemini-helium-low"));
    assert_eq!(t.description, "agy via ACP");
    assert_eq!(t.env.get("SOME_FLAG").map(String::as_str), Some("1"));
    assert_eq!(t.prompt, "you are a reviewer");
}

#[test]
fn peer_template_rejects_unknown_key() {
    let bad = AGY.replace("model:", "modle:");
    let err = parse_peer_template("agy", &bad).unwrap_err();
    assert!(err.contains("unknown frontmatter key"), "{err}");
    assert!(err.contains("modle"), "{err}");
}

#[test]
fn peer_template_rejects_non_acp_type() {
    let bad = AGY.replace("type: acp", "type: shadow");
    let err = parse_peer_template("agy", &bad).unwrap_err();
    assert!(err.contains("shadow"), "{err}");
    let missing = AGY.replace("type: acp\n", "");
    assert!(parse_peer_template("agy", &missing).is_err());
}

#[test]
fn peer_template_rejects_missing_description_and_command() {
    let no_desc = AGY.replace("description: agy via ACP\n", "");
    assert!(
        parse_peer_template("agy", &no_desc)
            .unwrap_err()
            .contains("description"),
        "missing description must error"
    );
    let no_cmd = AGY.replace(
        "command: [\"agy\", \"acp\", \"--dangerously-skip-permissions\"]\n",
        "",
    );
    assert!(
        parse_peer_template("agy", &no_cmd)
            .unwrap_err()
            .contains("command"),
        "missing command must error"
    );
    let empty_cmd = AGY.replace(
        "[\"agy\", \"acp\", \"--dangerously-skip-permissions\"]",
        "[]",
    );
    assert!(parse_peer_template("agy", &empty_cmd).is_err());
}

#[test]
fn peer_template_load_project_overrides_global_and_errors_scoped() {
    let tmp = TempDir::new("peers-load");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();
    let global_peers = xdg_config.join("oir").join("peers");
    write(&global_peers.join("agy.md"), AGY);
    write(
        &global_peers.join("broken.md"),
        &AGY.replace("type: acp", "type: bogus"),
    );
    let project_peers = cwd.join(".oir").join("peers");
    write(
        &project_peers.join("agy.md"),
        &AGY.replace("agy via ACP", "project agy"),
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.peer_templates.len(), 1);
    assert_eq!(cfg.peer_templates[0].description, "project agy");
    // The broken template is collected, not fatal, and config load
    // still succeeds for sessions that never touch peers.
    assert_eq!(cfg.peer_errors.len(), 1);
    assert_eq!(cfg.peer_errors[0].name, "broken");
}

#[test]
fn peer_template_max_parallel_key() {
    let tmp = TempDir::new("peers-parallel");
    let home = tmp.0.join("home");
    let xdg_config = tmp.0.join("xdg-config");
    let xdg_data = tmp.0.join("xdg-data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg_config, &xdg_data);
    let none_cli = CliOverrides::default();
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.peer_max_parallel, 4);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"peer_max_parallel": 2}"#,
    );
    let cfg = load_with(&cwd, &none_cli, &env).unwrap();
    assert_eq!(cfg.peer_max_parallel, 2);
    write(
        &cwd.join(".oir").join("config.json"),
        r#"{"peer_max_parallel": 0}"#,
    );
    assert!(load_with(&cwd, &none_cli, &env).is_err());
}
