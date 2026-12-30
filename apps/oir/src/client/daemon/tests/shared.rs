use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::super::test_support::TempTree;
use super::{CACHE_CAP, Shared};
use crate::kernel::config::{CacheRetention, CliOverrides};
use crate::kernel::store::SessionOptions;

fn write_config(cfg_dir: &Path, model: &str) {
    let text = serde_json::json!({
        "model": model,
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}, "m/two-longer": {"provider": "p"}},
    })
    .to_string();
    std::fs::write(cfg_dir.join("config.json"), text).unwrap();
}

fn fixture(name: &str) -> (TempTree, PathBuf, BTreeMap<String, String>) {
    let tree = TempTree::new("oir-shared", name);
    let cfg_dir = tree.cfg().to_path_buf();
    let work = tree.work().to_path_buf();
    write_config(&cfg_dir, "m/one");
    let env = BTreeMap::from([
        ("OIR_CONFIG_DIR".to_string(), cfg_dir.display().to_string()),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    (tree, work, env)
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
fn config_cache_is_bounded() {
    let (_cfg_dir, work, env) = fixture("cachecap");
    let shared = Shared::default();
    let mut last = None;
    for i in 0..(CACHE_CAP + 5) {
        let dir = work.join(format!("p{i}"));
        std::fs::create_dir_all(&dir).unwrap();
        let cfg = shared.config(&dir, &CliOverrides::default(), &env).unwrap();
        last = Some((dir, cfg));
    }
    assert_eq!(shared.lock_state().configs.len(), CACHE_CAP);
    let (dir, cfg) = last.unwrap();
    let again = shared.config(&dir, &CliOverrides::default(), &env).unwrap();
    assert!(
        Arc::ptr_eq(&cfg, &again),
        "the newest entry must stay cached after eviction"
    );
}

#[test]
fn config_cache_env_hash_isolates_retention() {
    let (_cfg_dir, work, env) = fixture("envhash");
    let mut long_env = env.clone();
    long_env.insert("PI_CACHE_RETENTION".to_string(), "long".to_string());
    let shared = Shared::default();
    let short = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert_eq!(short.cache_retention, CacheRetention::Short);
    let long = shared
        .config(&work, &CliOverrides::default(), &long_env)
        .unwrap();
    assert_eq!(long.cache_retention, CacheRetention::Long);
    assert!(
        !Arc::ptr_eq(&short, &long),
        "env hash must not alias the configs"
    );
    let short_again = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    assert!(Arc::ptr_eq(&short, &short_again));
    assert_eq!(
        shared.base_loads(),
        2,
        "long env must miss the short entry and parse"
    );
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
fn config_overrides_reuse_warm_base() {
    let (_cfg_dir, work, env) = fixture("overrides");
    let shared = Shared::default();
    let warm = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let overrides = CliOverrides {
        effort: Some("low".to_string()),
        output_format: Some("json".to_string()),
        ..CliOverrides::default()
    };
    let run = shared.config(&work, &overrides, &env).unwrap();
    assert_eq!(
        shared.base_loads(),
        1,
        "first Run with CLI overrides must reuse the warm base Config"
    );
    assert_eq!(run.effort, "low");
    assert_eq!(run.output_format, "json");
    assert_eq!(warm.effort, "high");
    assert_eq!(warm.output_format, "text");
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

#[cfg(feature = "tls")]
#[tokio::test]
async fn supervisor_is_cached_across_calls() {
    use crate::kernel::mcp::{McpServerConfig, McpTransport};
    let (_cfg_dir, work, env) = fixture("supcache");
    let (url, _log, handle) =
        crate::kernel::mcp::tests::http::start_http_mcp_mock(true, None, false).await;
    let shared = Shared::default();
    let base = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let mut cfg = (*base).clone();
    cfg.mcp_servers = vec![McpServerConfig {
        name: "web".to_owned(),
        transport: McpTransport::Http {
            url,
            headers: vec![],
        },
    }];
    let first = shared.supervisor(&cfg).await.expect("supervisor");
    let second = shared.supervisor(&cfg).await.expect("cached supervisor");
    assert!(
        Arc::ptr_eq(&first, &second),
        "second call must hit the cached Arc"
    );
    assert_eq!(first.catalog().len(), 1);
    assert_eq!(shared.lock_state().supervisors.len(), 1);
    handle.abort();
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
fn shared_store_memory_db_never_shared() {
    let (_cfg_dir, work, env) = fixture("memorydb");
    let shared = Shared::default();
    let base = shared
        .config(&work, &CliOverrides::default(), &env)
        .unwrap();
    let mut cfg = (*base).clone();
    cfg.db = std::path::PathBuf::from(":memory:");
    let mut h1 = shared.store(&cfg).unwrap();
    let sid = h1.create_session("cwd", SessionOptions::default()).unwrap();
    let h2 = shared.store(&cfg).unwrap();
    assert!(
        h2.get_session(&sid).unwrap().is_none(),
        "each :memory: store is its own database"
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

#[test]
fn override_config_is_cached_per_override_set() {
    let (_cfg_dir, work, env) = fixture("overcache");
    let shared = Shared::default();
    let overrides = CliOverrides {
        effort: Some("low".to_string()),
        output_format: Some("json".to_string()),
        ..CliOverrides::default()
    };
    let a = shared.config(&work, &overrides, &env).unwrap();
    let b = shared.config(&work, &overrides, &env).unwrap();
    assert!(Arc::ptr_eq(&a, &b), "same overrides must share one Arc");
    assert_eq!(shared.base_loads(), 1);
    let other = CliOverrides {
        effort: Some("max".to_string()),
        ..overrides.clone()
    };
    let c = shared.config(&work, &other, &env).unwrap();
    assert!(!Arc::ptr_eq(&a, &c), "different overrides must not alias");
    assert_eq!(c.effort, "max");
    assert_eq!(a.effort, "low");
    assert_eq!(shared.lock_state().configs.len(), 3);
}
