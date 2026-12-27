use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::shared::Shared;
use crate::kernel::config::CliOverrides;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("oir-bundle-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_config(cfg_dir: &Path, hook_cmd: &str) {
    let text = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}},
        "hooks": {"session_start": [hook_cmd]},
    })
    .to_string();
    std::fs::write(cfg_dir.join("config.json"), text).unwrap();
}

fn fixture(name: &str, hook_cmd: &str) -> (PathBuf, PathBuf, BTreeMap<String, String>) {
    let root = temp_dir(name);
    let cfg_dir = root.join("cfg");
    let work = root.join("work");
    let home = root.join("home");
    for d in [&cfg_dir, &work, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    write_config(&cfg_dir, hook_cmd);
    let env = BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
        ("HOME".to_string(), home.display().to_string()),
    ]);
    (cfg_dir, work, env)
}

#[test]
fn bundle_sessions_share_arc_and_hooks() {
    let (_cfg_dir, work, env) = fixture("shared", "true");
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(Arc::ptr_eq(&cfg1, &cfg2));
    let b1 = shared.bundle(&cfg1, &env);
    let b2 = shared.bundle(&cfg2, &env);
    assert!(
        Arc::ptr_eq(&b1, &b2),
        "same fingerprint hits the same bundle"
    );
    assert!(
        Arc::ptr_eq(&b1.hooks, &b2.hooks),
        "hooks Arc shared across sessions"
    );
    assert_eq!(b1.hooks.len(), 1);
    assert_eq!(b1.hooks[0].command, "true");
}

#[test]
fn bundle_hooks_reflect_config_change() {
    let (cfg_dir, work, env) = fixture("hookschange", "echo old");
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let b1 = shared.bundle(&cfg1, &env);
    assert_eq!(b1.hooks.len(), 1);
    assert_eq!(b1.hooks[0].command, "echo old");

    write_config(&cfg_dir, "echo new-longer-command");
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let b2 = shared.bundle(&cfg2, &env);
    assert!(!Arc::ptr_eq(&b1, &b2), "config change builds a new bundle");
    assert!(!Arc::ptr_eq(&b1.hooks, &b2.hooks));
    assert_eq!(b2.hooks.len(), 1);
    assert_eq!(b2.hooks[0].command, "echo new-longer-command");
    assert_eq!(b1.hooks[0].command, "echo old", "old bundle unaffected");
}

#[test]
fn bundle_append_system_prompt_follows_config_and_file() {
    let root = temp_dir("append");
    let cfg_dir = root.join("cfg");
    let work = root.join("work");
    for d in [&cfg_dir, &work] {
        std::fs::create_dir_all(d).unwrap();
    }
    write_config(&cfg_dir, "true");
    let base = std::fs::read_to_string(cfg_dir.join("config.json")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&base).unwrap();
    v["append_system_prompt_file"] = serde_json::json!("persona.md");
    std::fs::write(cfg_dir.join("config.json"), v.to_string()).unwrap();
    let persona = cfg_dir.join("persona.md");
    std::fs::write(&persona, "PERSONA-ONE").unwrap();
    let env = BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
        ("HOME".to_string(), root.join("home").display().to_string()),
    ]);
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert_eq!(cfg1.append_system_prompt.as_deref(), Some("PERSONA-ONE"));
    let b1 = shared.bundle(&cfg1, &env);
    assert_eq!(
        b1.append_system_prompt.as_deref(),
        Some("PERSONA-ONE"),
        "bundle carries the append separately"
    );
    assert!(
        b1.system_prompt.starts_with("You are oir"),
        "base prompt unchanged: {}",
        b1.system_prompt
    );
    assert!(
        !b1.system_prompt.contains("PERSONA-ONE"),
        "base must not include the append (children inherit the base)"
    );

    // Editing the append file alone (config.json untouched; different length
    // so the metadata fingerprint changes on coarse-mtime filesystems) must
    // miss both the Config and the Bundle cache.
    std::fs::write(&persona, "PERSONA-TWO-LONGER").unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        !Arc::ptr_eq(&cfg1, &cfg2),
        "config cache keyed on the append file too"
    );
    assert_eq!(
        cfg2.append_system_prompt.as_deref(),
        Some("PERSONA-TWO-LONGER")
    );
    let b2 = shared.bundle(&cfg2, &env);
    assert!(
        !Arc::ptr_eq(&b1, &b2),
        "bundle rebuilt on append file change"
    );
    assert_eq!(
        b2.append_system_prompt.as_deref(),
        Some("PERSONA-TWO-LONGER")
    );
}

#[test]
fn bundle_agents_md_change_rebuilds_root_system() {
    let (_cfg_dir, work, env) = fixture("agentsfp", "true");
    std::fs::write(work.join("AGENTS.md"), "RULES-ONE").unwrap();
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let b1 = shared.bundle(&cfg, &env);
    let r1 = b1.root_system.as_ref().expect("no mcp -> root system");
    assert!(r1.contains("RULES-ONE"), "root system embeds AGENTS.md");
    std::fs::write(work.join("AGENTS.md"), "RULES-TWO-LONGER").unwrap();
    let b2 = shared.bundle(&cfg, &env);
    assert!(
        !Arc::ptr_eq(&b1, &b2),
        "AGENTS.md edit must rebuild the cached bundle"
    );
    let r2 = b2.root_system.as_ref().expect("no mcp -> root system");
    assert!(
        r2.contains("RULES-TWO-LONGER") && !r2.contains("RULES-ONE"),
        "root system reflects the edited AGENTS.md"
    );
}
#[test]
fn bundle_agent_template_change_rebuilds_config() {
    let (cfg_dir, work, env) = fixture("agentstpl", "true");
    let agents = cfg_dir.join("agents");
    std::fs::create_dir_all(&agents).unwrap();
    let path = agents.join("reviewer.md");
    std::fs::write(
        &path,
        "---\ndescription: read-only reviewer\n---\nYou review.\n",
    )
    .unwrap();
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        cfg1.subagent_templates.iter().any(|t| t.name == "reviewer"),
        "template file loaded"
    );
    // Editing the template alone (config.json untouched; different length
    // so the metadata fingerprint changes on coarse-mtime filesystems).
    std::fs::write(
        &path,
        "---\ndescription: strict read-only reviewer\n---\nYou review strictly.\n",
    )
    .unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        !Arc::ptr_eq(&cfg1, &cfg2),
        "template edit must rebuild the cached Config"
    );
    let t = cfg2
        .subagent_templates
        .iter()
        .find(|t| t.name == "reviewer")
        .unwrap();
    assert_eq!(t.description, "strict read-only reviewer");
}
