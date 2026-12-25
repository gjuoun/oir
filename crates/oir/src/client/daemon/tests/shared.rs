use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use super::Shared;
use crate::kernel::config::CliOverrides;
use crate::kernel::store::SessionOptions;

fn temp_dir(name: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("oir-shared-{name}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_config(cfg_dir: &Path, model: &str) {
    let text = serde_json::json!({
        "model": model,
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}, "m/two-longer": {"provider": "p"}},
    })
    .to_string();
    std::fs::write(cfg_dir.join("config.json"), text).unwrap();
}

fn fixture(name: &str) -> (PathBuf, PathBuf, BTreeMap<String, String>) {
    let root = temp_dir(name);
    let cfg_dir = root.join("cfg");
    let work = root.join("work");
    let home = root.join("home");
    for d in [&cfg_dir, &work, &home] {
        std::fs::create_dir_all(d).unwrap();
    }
    write_config(&cfg_dir, "m/one");
    let env = BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
        ("HOME".to_string(), home.display().to_string()),
    ]);
    (cfg_dir, work, env)
}

#[test]
fn same_fingerprint_hits_same_arc() {
    let (_cfg_dir, work, env) = fixture("hit");
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(
        Arc::ptr_eq(&cfg1, &cfg2),
        "second load must hit the cached Arc"
    );
    let b1 = shared.bundle(&cfg1, &env);
    let b2 = shared.bundle(&cfg2, &env);
    assert!(Arc::ptr_eq(&b1, &b2));
    assert!(Arc::ptr_eq(&b1.skills, &b2.skills));
    assert!(Arc::ptr_eq(&b1.commands, &b2.commands));
    assert!(Arc::ptr_eq(&b1.system_prompt, &b2.system_prompt));
}

#[test]
fn config_change_is_visible() {
    let (cfg_dir, work, env) = fixture("cfgchange");
    let shared = Shared::default();
    let cfg1 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert_eq!(cfg1.model.as_deref(), Some("m/one"));
    write_config(&cfg_dir, "m/two-longer");
    let cfg2 = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert_eq!(cfg2.model.as_deref(), Some("m/two-longer"));
    assert!(!Arc::ptr_eq(&cfg1, &cfg2));
}

#[test]
fn skill_change_is_visible_in_prompt() {
    let (cfg_dir, work, env) = fixture("skillchange");
    let skill_dir = cfg_dir.join("skills").join("demo");
    std::fs::create_dir_all(&skill_dir).unwrap();
    let write_skill = |desc: &str| {
        std::fs::write(
            skill_dir.join("SKILL.md"),
            format!("---\nname: demo\ndescription: {desc}\n---\nbody\n"),
        )
        .unwrap();
    };
    write_skill("first version");
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let b1 = shared.bundle(&cfg, &env);
    assert!(
        b1.system_prompt.contains("first version"),
        "{}",
        b1.system_prompt
    );
    write_skill("second version with more words");
    let b2 = shared.bundle(&cfg, &env);
    assert!(
        b2.system_prompt.contains("second version"),
        "{}",
        b2.system_prompt
    );
    assert!(!Arc::ptr_eq(&b1, &b2));
}

#[test]
fn command_change_is_visible() {
    let (cfg_dir, work, env) = fixture("cmdchange");
    let cmd_dir = cfg_dir.join("commands");
    std::fs::create_dir_all(&cmd_dir).unwrap();
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    std::fs::write(
        cmd_dir.join("demo.md"),
        "---\ndescription: d\n---\nfirst template\n",
    )
    .unwrap();
    let b1 = shared.bundle(&cfg, &env);
    let found = b1.commands.find("demo").expect("demo command");
    assert!(
        found.template.contains("first template"),
        "{}",
        found.template
    );
    std::fs::write(
        cmd_dir.join("demo.md"),
        "---\ndescription: d\n---\nsecond template with more words\n",
    )
    .unwrap();
    let b2 = shared.bundle(&cfg, &env);
    let found = b2.commands.find("demo").expect("demo command");
    assert!(
        found.template.contains("second template"),
        "{}",
        found.template
    );
}

#[test]
fn gate_write_roots_apply_per_cfg_clone() {
    let (_cfg_dir, work, env) = fixture("gate");
    let extra_a = work.join("a");
    let extra_b = work.join("b");
    std::fs::create_dir_all(&extra_a).unwrap();
    std::fs::create_dir_all(&extra_b).unwrap();
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let base = shared.gate_base(&cfg, &env).unwrap();
    assert_eq!(base.write_roots.len(), 1);
    let ga = base
        .clone()
        .with_write_roots(std::slice::from_ref(&extra_a));
    let gb = base
        .clone()
        .with_write_roots(std::slice::from_ref(&extra_b));
    assert_eq!(ga.write_roots.len(), 2);
    assert_eq!(gb.write_roots.len(), 2);
    assert_ne!(ga.write_roots, gb.write_roots);
    assert_eq!(base.write_roots.len(), 1, "base ctx must stay unchanged");
}

#[test]
fn bad_permissions_still_error() {
    let (_cfg_dir, work, env) = fixture("badperm");
    let oir_dir = work.join(".oir");
    std::fs::create_dir_all(&oir_dir).unwrap();
    std::fs::write(
        oir_dir.join("config.json"),
        "{\"permissions\":{\"deny\":\"oops-not-an-array\"}}",
    )
    .unwrap();
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let err = shared.gate_base(&cfg, &env).unwrap_err();
    assert!(err.contains("invalid permissions"), "{err}");
    // Not cached as a success: a second call errors again.
    assert!(shared.gate_base(&cfg, &env).is_err());
}

#[tokio::test]
async fn supervisor_none_without_servers() {
    let (_cfg_dir, work, env) = fixture("supnone");
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(shared.supervisor(&cfg).await.is_none());
}

#[test]
fn shared_store_sessions_share_one_connection() {
    let (_cfg_dir, work, env) = fixture("sharedstore");
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let mut h1 = shared.store(&cfg).unwrap();
    let sid = h1.create_session("cwd", SessionOptions::default()).unwrap();
    let h2 = shared.store(&cfg).unwrap();
    assert!(h2.get_session(&sid).unwrap().is_some());
    drop(h1);
    drop(h2);
    let h3 = shared.store(&cfg).unwrap();
    assert!(
        h3.get_session(&sid).unwrap().is_some(),
        "store must be reusable after handles are returned"
    );
    assert_eq!(shared.lock_state().stores.len(), 1);
}

#[test]
fn shared_store_different_dbs_isolated() {
    let (_a_dir, work_a, env_a) = fixture("dbisoa");
    let (_b_dir, work_b, env_b) = fixture("dbisob");
    let shared = Shared::default();
    let cfg_a = shared
        .config(&work_a, &CliOverrides::default(), &env_a)
        .unwrap();
    let cfg_b = shared
        .config(&work_b, &CliOverrides::default(), &env_b)
        .unwrap();
    let mut ha = shared.store(&cfg_a).unwrap();
    let sid = ha.create_session("cwd", SessionOptions::default()).unwrap();
    let hb = shared.store(&cfg_b).unwrap();
    assert!(hb.get_session(&sid).unwrap().is_none());
    assert_eq!(shared.lock_state().stores.len(), 2);
}

#[test]
fn shared_store_no_save_never_shared() {
    let (_cfg_dir, work, env) = fixture("nosave");
    let shared = Shared::default();
    let overrides = CliOverrides {
        no_save: true,
        ..CliOverrides::default()
    };
    let cfg = shared.config(&work, &overrides, &env).unwrap();
    assert!(cfg.no_save);
    let mut h1 = shared.store(&cfg).unwrap();
    let sid = h1.create_session("cwd", SessionOptions::default()).unwrap();
    let h2 = shared.store(&cfg).unwrap();
    assert!(
        h2.get_session(&sid).unwrap().is_none(),
        "each --no-save session keeps its own memory db"
    );
    assert!(shared.lock_state().stores.is_empty());
}

#[test]
fn shared_store_many_checkouts_one_connection() {
    let (_cfg_dir, work, env) = fixture("manycheckout");
    let shared = Shared::default();
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let mut handles: Vec<_> = (0..8).map(|_| shared.store(&cfg).unwrap()).collect();
    let sid = handles[0]
        .create_session("cwd", SessionOptions::default())
        .unwrap();
    assert!(handles[7].get_session(&sid).unwrap().is_some());
    assert_eq!(shared.lock_state().stores.len(), 1);
}
