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
fn removed_permissions_key_errors_at_load() {
    let (_cfg_dir, work, env) = fixture("badperm");
    let oir_dir = work.join(".oir");
    std::fs::create_dir_all(&oir_dir).unwrap();
    std::fs::write(
        oir_dir.join("config.json"),
        "{\"permissions\":{\"deny\":\"oops-not-an-array\"}}",
    )
    .unwrap();
    let shared = Shared::default();
    let err = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap_err()
        .to_string();
    assert!(
        err.contains("permissions") && err.contains("removed"),
        "{err}"
    );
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
