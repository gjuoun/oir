use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::super::shared::Shared;
use super::super::test_support::TempTree;
use crate::kernel::config::CliOverrides;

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

fn fixture(name: &str, hook_cmd: &str) -> (TempTree, PathBuf, BTreeMap<String, String>) {
    let tree = TempTree::new("oir-bundle", name);
    let cfg_dir = tree.cfg().to_path_buf();
    let work = tree.work().to_path_buf();
    write_config(&cfg_dir, hook_cmd);
    let env = BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    (tree, work, env)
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
    let tree = TempTree::new("oir-bundle", "append");
    let cfg_dir = tree.cfg().to_path_buf();
    let work = tree.work().to_path_buf();
    write_config(&cfg_dir, "true");
    let base = std::fs::read_to_string(cfg_dir.join("config.json")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&base).unwrap();
    v["append_system_prompt_file"] = serde_json::json!("persona.md");
    std::fs::write(cfg_dir.join("config.json"), v.to_string()).unwrap();
    let persona = cfg_dir.join("persona.md");
    std::fs::write(&persona, "PERSONA-ONE").unwrap();
    let env = BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
        ("HOME".to_string(), tree.home().display().to_string()),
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

#[test]
fn config_cache_rebuilds_on_peer_template_change() {
    let (cfg_dir, work, env) = fixture("peersfp", "true");
    let peers = cfg_dir.join("peers");
    std::fs::create_dir_all(&peers).unwrap();
    let path = peers.join("deep.md");
    std::fs::write(
        &path,
        "---\ntype: oir\ndescription: reviewer\nmodel: m/one\n---\nYou review.\n",
    )
    .unwrap();
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(cfg1.peer_templates.iter().any(|t| t.name == "deep"));
    // Editing the peer template alone must rebuild the cached Config.
    std::fs::write(
        &path,
        "---\ntype: oir\ndescription: strict reviewer\nmodel: m/one\n---\nYou review strictly.\n",
    )
    .unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        !Arc::ptr_eq(&cfg1, &cfg2),
        "peer template edit must rebuild the cached Config"
    );
    let t = cfg2
        .peer_templates
        .iter()
        .find(|t| t.name == "deep")
        .unwrap();
    assert_eq!(t.description, "strict reviewer");
}

#[test]
fn bundle_layerfs_config_skips_prebuilt_root_prompt() {
    let tree = TempTree::new("oir-bundle", "layerfs");
    let cfg_dir = tree.cfg().to_path_buf();
    let work = tree.work().to_path_buf();
    write_config(&cfg_dir, "true");
    let env = BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let bundle = shared.bundle(&cfg, &env);
    assert!(
        bundle.root_system.is_some(),
        "default config keeps the prebuilt root prompt"
    );
    let base = std::fs::read_to_string(cfg_dir.join("config.json")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&base).unwrap();
    v["experimental_layerfs"] = serde_json::json!(true);
    std::fs::write(cfg_dir.join("config.json"), v.to_string()).unwrap();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(cfg.experimental_layerfs);
    let bundle = shared.bundle(&cfg, &env);
    assert!(
        bundle.root_system.is_none(),
        "the per-session <layerfs> section disables the shared prebuilt root prompt"
    );
    // Rendered per session; this env has no PATH, so it carries the install hint.
    let section = crate::kernel::turn::layerfs_config_section(&cfg, &env, "sid1").unwrap();
    assert!(section.starts_with("<layerfs>\n"), "{section}");
    assert!(section.contains("is not installed"), "{section}");
}

#[path = "bundle_peers.rs"]
mod bundle_peers;
