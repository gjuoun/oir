use super::super::shared::Shared;
use super::super::test_support::{
    TempTree, agent_template_text, env_for, fixture_with_config, load_ok, peer_template_text,
    write_template,
};
use crate::kernel::config::Config;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
fn config_text(hook_cmd: &str) -> String {
    serde_json::json!({
        "model":"m/one",
        "providers":{"p":{"api":"openai-compatible","base_url":"http://127.0.0.1:9/v1","api_key":"k"}},
        "models":{"m/one":{"provider":"p"}}, "hooks":{"session_start":[hook_cmd]},
    })
    .to_string()
}
fn write_config(cfg_dir: &Path, hook_cmd: &str) {
    std::fs::write(cfg_dir.join("config.json"), config_text(hook_cmd)).unwrap();
}
fn fixture(name: &str, hook_cmd: &str) -> (TempTree, PathBuf, BTreeMap<String, String>) {
    fixture_with_config("oir-bundle", name, &config_text(hook_cmd))
}
/// Editing a template file alone must rebuild the cached Config and the
/// reloaded template must carry the new description.
#[allow(clippy::too_many_arguments)]
fn assert_rebuilds_on_template_edit(
    shared: &Shared,
    work: &Path,
    env: &BTreeMap<String, String>,
    path: &Path,
    first_desc: &str,
    second_text: &str,
    second_desc: &str,
    description_of: impl Fn(&Config) -> String,
) {
    let cfg1 = load_ok(shared, work, env);
    assert_eq!(description_of(&cfg1), first_desc, "initial template loaded");
    std::fs::write(path, second_text).unwrap();
    let cfg2 = load_ok(shared, work, env);
    let __a = !Arc::ptr_eq(&cfg1, &cfg2);
    assert!(__a, "template edit must rebuild the cached Config");
    assert_eq!(description_of(&cfg2), second_desc, "edited description");
}
#[test]
fn bundle_sessions_share_arc_and_hooks() {
    let (_cfg_dir, work, env) = fixture("shared", "true");
    let shared = Shared::default();
    let cfg1 = load_ok(&shared, &work, &env);
    let cfg2 = load_ok(&shared, &work, &env);
    assert!(Arc::ptr_eq(&cfg1, &cfg2));
    let b1 = shared.bundle(&cfg1, &env);
    let b2 = shared.bundle(&cfg2, &env);
    let __a = Arc::ptr_eq(&b1, &b2);
    assert!(__a, "same fingerprint hits the same bundle");
    let __a = Arc::ptr_eq(&b1.hooks, &b2.hooks);
    assert!(__a, "hooks Arc shared across sessions");
    assert_eq!(b1.hooks.len(), 1);
    assert_eq!(b1.hooks[0].command, "true");
}
#[test]
fn bundle_hooks_reflect_config_change() {
    let (cfg_dir, work, env) = fixture("hookschange", "echo old");
    let shared = Shared::default();
    let cfg1 = load_ok(&shared, &work, &env);
    let b1 = shared.bundle(&cfg1, &env);
    assert_eq!(b1.hooks.len(), 1);
    assert_eq!(b1.hooks[0].command, "echo old");
    write_config(&cfg_dir, "echo new-longer-command");
    let cfg2 = load_ok(&shared, &work, &env);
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
    write_config(&cfg_dir, "true");
    let base = std::fs::read_to_string(cfg_dir.join("config.json")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&base).unwrap();
    v["append_system_prompt_file"] = serde_json::json!("persona.md");
    std::fs::write(cfg_dir.join("config.json"), v.to_string()).unwrap();
    let persona = cfg_dir.join("persona.md");
    std::fs::write(&persona, "PERSONA-ONE").unwrap();
    let env = env_for(&tree);
    let work = tree.work().to_path_buf();
    let shared = Shared::default();
    let cfg1 = load_ok(&shared, &work, &env);
    assert_eq!(cfg1.append_system_prompt.as_deref(), Some("PERSONA-ONE"));
    let b1 = shared.bundle(&cfg1, &env);
    let __a = b1.append_system_prompt.as_deref();
    let __b = Some("PERSONA-ONE");
    assert_eq!(__a, __b, "bundle carries the append separately");
    let __a = b1.system_prompt.starts_with("You are oir");
    assert!(__a, "base prompt unchanged: {}", b1.system_prompt);
    let __m = "base must not include the append (children inherit the base)";
    assert!(!b1.system_prompt.contains("PERSONA-ONE"), "{__m}");
    // Editing the append file alone (config.json untouched; different length
    // so the metadata fingerprint changes on coarse-mtime filesystems) must
    // miss both the Config and the Bundle cache.
    std::fs::write(&persona, "PERSONA-TWO-LONGER").unwrap();
    let cfg2 = load_ok(&shared, &work, &env);
    let __a = !Arc::ptr_eq(&cfg1, &cfg2);
    assert!(__a, "config cache keyed on the append file too");
    let __a = cfg2.append_system_prompt.as_deref();
    assert_eq!(__a, Some("PERSONA-TWO-LONGER"));
    let b2 = shared.bundle(&cfg2, &env);
    let __a = !Arc::ptr_eq(&b1, &b2);
    assert!(__a, "bundle rebuilt on append file change");
    let __a = b2.append_system_prompt.as_deref();
    assert_eq!(__a, Some("PERSONA-TWO-LONGER"));
}
#[test]
fn bundle_agents_md_change_rebuilds_root_system() {
    let (_cfg_dir, work, env) = fixture("agentsfp", "true");
    std::fs::write(work.join("AGENTS.md"), "RULES-ONE").unwrap();
    let shared = Shared::default();
    let cfg = load_ok(&shared, &work, &env);
    let b1 = shared.bundle(&cfg, &env);
    let r1 = b1.root_system.as_ref().expect("no mcp -> root system");
    assert!(r1.contains("RULES-ONE"), "root system embeds AGENTS.md");
    std::fs::write(work.join("AGENTS.md"), "RULES-TWO-LONGER").unwrap();
    let b2 = shared.bundle(&cfg, &env);
    let __a = !Arc::ptr_eq(&b1, &b2);
    assert!(__a, "AGENTS.md edit must rebuild the cached bundle");
    let r2 = b2.root_system.as_ref().expect("no mcp -> root system");
    let __a = r2.contains("RULES-TWO-LONGER") && !r2.contains("RULES-ONE");
    assert!(__a, "root system reflects the edited AGENTS.md");
}
#[test]
fn bundle_agent_template_change_rebuilds_config() {
    let (cfg_dir, work, env) = fixture("agentstpl", "true");
    let path = cfg_dir.join("agents").join("reviewer.md");
    write_template(&path, &agent_template_text("read-only reviewer"));
    let shared = Shared::default();
    assert_rebuilds_on_template_edit(
        &shared,
        &work,
        &env,
        &path,
        "read-only reviewer",
        &agent_template_text("strict read-only reviewer"),
        "strict read-only reviewer",
        |cfg| {
            cfg.subagent_templates
                .iter()
                .find(|t| t.name == "reviewer")
                .map_or_default(|t| t.description.clone())
        },
    );
}
#[test]
fn config_cache_rebuilds_on_peer_template_change() {
    let (cfg_dir, work, env) = fixture("peersfp", "true");
    let path = cfg_dir.join("peers").join("deep.md");
    write_template(&path, &peer_template_text("reviewer"));
    let shared = Shared::default();
    assert_rebuilds_on_template_edit(
        &shared,
        &work,
        &env,
        &path,
        "reviewer",
        &peer_template_text("strict reviewer"),
        "strict reviewer",
        |cfg| {
            cfg.peer_templates
                .iter()
                .find(|t| t.name == "deep")
                .map_or_default(|t| t.description.clone())
        },
    );
}
#[path = "bundle_peers.rs"]
mod bundle_peers;
