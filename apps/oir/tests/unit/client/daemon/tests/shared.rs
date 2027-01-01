use super::super::test_support::{TempTree, fixture_with_config, load, load_ok};
use super::{CACHE_CAP, Shared, canonical_db};
use crate::kernel::config::{CacheRetention, CliOverrides};
use crate::kernel::store::SessionOptions;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
fn config_text(model: &str) -> String {
    serde_json::json!({
        "model": model,
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}, "m/two-longer": {"provider": "p"}},
    })
    .to_string()
}
fn write_config(cfg_dir: &Path, model: &str) {
    std::fs::write(cfg_dir.join("config.json"), config_text(model)).unwrap();
}
fn fixture(name: &str) -> (TempTree, PathBuf, BTreeMap<String, String>) {
    fixture_with_config("oir-shared", name, &config_text("m/one"))
}
#[test]
fn config_cache_cases() {
    // same_fingerprint_hits_same_arc
    {
        let (_cfg_dir, work, env) = fixture("hit");
        let shared = Shared::default();
        let cfg1 = load_ok(&shared, &work, &env);
        let cfg2 = load_ok(&shared, &work, &env);
        let __a = Arc::ptr_eq(&cfg1, &cfg2);
        assert!(__a, "same-work: second load must hit the cached Arc");
        let b1 = shared.bundle(&cfg1, &env);
        let b2 = shared.bundle(&cfg2, &env);
        assert!(Arc::ptr_eq(&b1, &b2), "same-work bundle");
        let __a = Arc::ptr_eq(&b1.system_prompt, &b2.system_prompt);
        assert!(__a, "same-work system prompt");
    }
    // config_cache_is_bounded
    {
        let (_cfg_dir, work, env) = fixture("cachecap");
        let shared = Shared::default();
        let mut last = None;
        for i in 0..(CACHE_CAP + 5) {
            let dir = work.join(format!("p{i}"));
            std::fs::create_dir_all(&dir).unwrap();
            last = Some((dir.clone(), load_ok(&shared, &dir, &env)));
        }
        let __a = shared.lock_state().configs.len();
        assert_eq!(__a, CACHE_CAP, "bounded: cache cap");
        let (dir, cfg) = last.unwrap();
        let again = load_ok(&shared, &dir, &env);
        assert!(Arc::ptr_eq(&cfg, &again), "bounded: newest stays cached");
    }
    // config_cache_env_hash_isolates_retention
    {
        let (_cfg_dir, work, env) = fixture("envhash");
        let mut long_env = env.clone();
        long_env.insert("PI_CACHE_RETENTION".to_string(), "long".to_string());
        let shared = Shared::default();
        let short = load_ok(&shared, &work, &env);
        let __m = "envhash short";
        assert_eq!(short.cache_retention, CacheRetention::Short, "{__m}");
        let long = load_ok(&shared, &work, &long_env);
        assert_eq!(long.cache_retention, CacheRetention::Long, "envhash long");
        let __a = !Arc::ptr_eq(&short, &long);
        assert!(__a, "envhash: env hash must not alias the configs");
        let short_again = load_ok(&shared, &work, &env);
        assert!(Arc::ptr_eq(&short, &short_again), "envhash short again");
        let __m = "envhash: long env must miss the short entry and parse";
        assert_eq!(shared.base_loads(), 2, "{__m}");
    }
    // config_change_is_visible
    {
        let (cfg_dir, work, env) = fixture("cfgchange");
        let shared = Shared::default();
        let cfg1 = load_ok(&shared, &work, &env);
        let __a = cfg1.model.as_deref();
        assert_eq!(__a, Some("m/one"), "cfgchange initial model");
        write_config(&cfg_dir, "m/two-longer");
        let cfg2 = load_ok(&shared, &work, &env);
        let __a = cfg2.model.as_deref();
        assert_eq!(__a, Some("m/two-longer"), "cfgchange edited model");
        assert!(!Arc::ptr_eq(&cfg1, &cfg2), "cfgchange new arc");
    }
    // config_overrides_reuse_warm_base
    {
        let (_cfg_dir, work, env) = fixture("overrides");
        let shared = Shared::default();
        let warm = load_ok(&shared, &work, &env);
        let overrides = CliOverrides {
            effort: Some("low".to_string()),
            output_format: Some("json".to_string()),
            ..CliOverrides::default()
        };
        let run = shared.config(&work, &overrides, &env).unwrap();
        assert_eq!(shared.base_loads(), 1, "overrides: reuse warm base");
        assert_eq!(run.effort, "low", "overrides run effort");
        assert_eq!(run.output_format, "json", "overrides run format");
        assert_eq!(warm.effort, "high", "overrides warm effort");
        assert_eq!(warm.output_format, "text", "overrides warm format");
    }
    // removed_permissions_key_errors_at_load
    {
        let (_cfg_dir, work, env) = fixture("badperm");
        let oir_dir = work.join(".oir");
        std::fs::create_dir_all(&oir_dir).unwrap();
        let __a0 = "{\"permissions\":{\"deny\":\"oops-not-an-array\"}}";
        std::fs::write(oir_dir.join("config.json"), __a0).unwrap();
        let shared = Shared::default();
        let err = load(&shared, &work, &env).unwrap_err().to_string();
        let __a = err.contains("permissions") && err.contains("removed");
        assert!(__a, "badperm: {err}");
    }
    // override_config_is_cached_per_override_set
    {
        let (_cfg_dir, work, env) = fixture("overcache");
        let shared = Shared::default();
        let overrides = CliOverrides {
            effort: Some("low".to_string()),
            output_format: Some("json".to_string()),
            ..CliOverrides::default()
        };
        let a = shared.config(&work, &overrides, &env).unwrap();
        let b = shared.config(&work, &overrides, &env).unwrap();
        let __a = Arc::ptr_eq(&a, &b);
        assert!(__a, "overcache: same overrides must share one Arc");
        assert_eq!(shared.base_loads(), 1, "overcache base_loads");
        let other = CliOverrides {
            effort: Some("max".to_string()),
            ..overrides.clone()
        };
        let c = shared.config(&work, &other, &env).unwrap();
        let __a = !Arc::ptr_eq(&a, &c);
        assert!(__a, "overcache: different overrides must not alias");
        assert_eq!(c.effort, "max", "overcache other effort");
        assert_eq!(a.effort, "low", "overcache a effort");
        let __a = shared.lock_state().configs.len();
        assert_eq!(__a, 3, "overcache configs len");
    }
}
#[tokio::test]
async fn supervisor_none_without_servers() {
    let (_cfg_dir, work, env) = fixture("supnone");
    let shared = Shared::default();
    let cfg = load_ok(&shared, &work, &env);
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
    let base = load_ok(&shared, &work, &env);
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
    let __a = Arc::ptr_eq(&first, &second);
    assert!(__a, "second call must hit the cached Arc");
    assert_eq!(first.catalog().len(), 1);
    assert_eq!(shared.lock_state().supervisors.len(), 1);
    handle.abort();
}
#[test]
fn shared_store_cases() {
    // shared_store_sessions_share_one_connection
    {
        let (_cfg_dir, work, env) = fixture("sharedstore");
        let shared = Shared::default();
        let cfg = load_ok(&shared, &work, &env);
        let mut h1 = shared.store(&cfg).unwrap();
        let sid = h1.create_session("cwd", SessionOptions::default()).unwrap();
        let h2 = shared.store(&cfg).unwrap();
        let __a = h2.get_session(&sid).unwrap().is_some();
        assert!(__a, "sharedstore: h2 sees session");
        drop(h1);
        drop(h2);
        let h3 = shared.store(&cfg).unwrap();
        let __a = h3.get_session(&sid).unwrap().is_some();
        assert!(__a, "sharedstore: store reusable after return");
        let __a = shared.lock_state().stores.len();
        assert_eq!(__a, 1, "sharedstore stores len");
    }
    // shared_store_different_dbs_isolated
    {
        let (_a_dir, work_a, env_a) = fixture("dbisoa");
        let (_b_dir, work_b, env_b) = fixture("dbisob");
        let shared = Shared::default();
        let cfg_a = load_ok(&shared, &work_a, &env_a);
        let cfg_b = load_ok(&shared, &work_b, &env_b);
        let mut ha = shared.store(&cfg_a).unwrap();
        let sid = ha.create_session("cwd", SessionOptions::default()).unwrap();
        let hb = shared.store(&cfg_b).unwrap();
        let __a = hb.get_session(&sid).unwrap().is_none();
        assert!(__a, "dbiso: b must not see a session");
        assert_eq!(shared.lock_state().stores.len(), 2, "dbiso stores len");
    }
    // shared_store_memory_db_never_shared
    {
        let (_cfg_dir, work, env) = fixture("memorydb");
        let shared = Shared::default();
        let base = load_ok(&shared, &work, &env);
        let mut cfg = (*base).clone();
        cfg.db = PathBuf::from(":memory:");
        let mut h1 = shared.store(&cfg).unwrap();
        let sid = h1.create_session("cwd", SessionOptions::default()).unwrap();
        let h2 = shared.store(&cfg).unwrap();
        let __a = h2.get_session(&sid).unwrap().is_none();
        assert!(__a, "memorydb: each :memory: store is its own database");
        let __a = shared.lock_state().stores.is_empty();
        assert!(__a, "memorydb: stores empty");
    }
    // concurrent_store_open_single_connection
    {
        let (cfg_dir, work, env) = fixture("concurrent");
        let shared = Shared::default();
        let cfg = load_ok(&shared, &work, &env);
        let expected = canonical_db(&cfg_dir.join("oir.db"));
        let opened: Vec<_> = std::thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|i| {
                    let (shared, env, cfg) = (&shared, &env, &cfg);
                    scope.spawn(move || {
                        if i % 2 == 0 {
                            shared.preload_default_store(env);
                            None
                        } else {
                            Some(shared.store(cfg).expect("concurrent open"))
                        }
                    })
                })
                .collect();
            handles
                .into_iter()
                .filter_map(|h| h.join().unwrap())
                .collect()
        });
        assert_eq!(opened.len(), 4, "every store() call succeeds");
        let mut h1 = opened[0].clone();
        let sid = h1.create_session("cwd", SessionOptions::default()).unwrap();
        let h2 = opened[3].clone();
        assert!(h2.get_session(&sid).unwrap().is_some(), "handles share db");
        let first_id = opened[0].identity();
        assert!(opened.iter().all(|h| h.identity() == first_id), "one open");
        let st = shared.lock_state();
        assert_eq!(st.stores.len(), 1, "concurrent stores len");
        assert_eq!(st.canonical.len(), 1, "concurrent canonical len");
        assert_eq!(st.canonical.values().next().unwrap(), &expected);
        let cached = st.stores.values().next().unwrap();
        assert_eq!(cached.identity(), first_id, "cached store is that open");
    }
    // shared_store_many_checkouts_one_connection
    {
        let (_cfg_dir, work, env) = fixture("manycheckout");
        let shared = Shared::default();
        let cfg = load_ok(&shared, &work, &env);
        let mut handles: Vec<_> = (0..8).map(|_| shared.store(&cfg).unwrap()).collect();
        let __c1 = handles[0].create_session("cwd", SessionOptions::default());
        let sid = __c1.unwrap();
        let __a = handles[7].get_session(&sid).unwrap().is_some();
        assert!(__a, "manycheckout: last handle sees session");
        let __a = shared.lock_state().stores.len();
        assert_eq!(__a, 1, "manycheckout stores len");
    }
}
