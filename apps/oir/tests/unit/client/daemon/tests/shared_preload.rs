use super::super::test_support::{TempTree, fixture_with_config, load_ok, wait_until};
use super::{Shared, bundle_key, canonical_db};
use crate::client::daemon::preload::spawn_with_env;
use crate::kernel::catalog::Credential;
use crate::kernel::config::{self, CliOverrides};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

fn config_text(api_key: &str, append: Option<&str>) -> String {
    let mut v = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": api_key}},
        "models": {"m/one": {"provider": "p"}},
    });
    if let Some(a) = append {
        v["append_system_prompt"] = serde_json::json!(a);
    }
    v.to_string()
}

fn fixture(name: &str) -> (TempTree, PathBuf, BTreeMap<String, String>) {
    fixture_with_config("oir-shared-pre", name, &config_text("k", None))
}

#[test]
fn bundle_key_separates_fingerprint_boundaries() {
    let (_cfg_dir, work, env) = fixture("bundlekey");
    let shared = Shared::default();
    let cfg = load_ok(&shared, &work, &env);
    let a = bundle_key(&cfg, "ab", "c");
    let b = bundle_key(&cfg, "a", "bc");
    assert_ne!(
        a, b,
        "length prefixes keep (cfg_fp, context_fp) unambiguous"
    );
    assert_eq!(a, bundle_key(&cfg, "ab", "c"));
}

#[test]
fn config_profile_bundles_are_isolated() {
    let tree = TempTree::new("oir-shared-pre", "profiles");
    let home = tree.home();
    for (profile, append) in [("default", "DEFAULT-APPEND"), ("relay", "RELAY-APPEND")] {
        let dir = home.join(".oir").join("profile").join(profile);
        std::fs::create_dir_all(&dir).unwrap();
        let text = config_text("k", Some(append));
        std::fs::write(dir.join("config.json"), text).unwrap();
    }
    // HOME-based profile roots: no OIR_CONFIG_DIR so each profile resolves
    // a different config dir and fingerprint.
    let env = BTreeMap::from([("HOME".to_string(), home.display().to_string())]);
    let work = tree.work().to_path_buf();
    let shared = Shared::default();
    let relay = CliOverrides {
        profile: Some("relay".to_owned()),
        ..CliOverrides::default()
    };
    let relay_cfg = shared.config(&work, &relay, &env).unwrap();
    let default_cfg = load_ok(&shared, &work, &env);
    assert_eq!(relay_cfg.profile, "relay");
    assert_eq!(default_cfg.profile, "default");
    let relay_bundle = shared.bundle(&relay_cfg, &env);
    let default_bundle = shared.bundle(&default_cfg, &env);
    let relay_sys = relay_bundle.root_system.as_ref().unwrap();
    let default_sys = default_bundle.root_system.as_ref().unwrap();
    assert!(relay_sys.contains("RELAY-APPEND"), "{relay_sys}");
    assert!(!relay_sys.contains("DEFAULT-APPEND"), "{relay_sys}");
    assert!(default_sys.contains("DEFAULT-APPEND"), "{default_sys}");
    assert!(!default_sys.contains("RELAY-APPEND"), "{default_sys}");
    assert!(
        !Arc::ptr_eq(&relay_bundle, &default_bundle),
        "profiles must not share a bundle"
    );
    // config A then bundle B then bundle A must not cross-reuse the fp.
    let _ = load_ok(&shared, &work, &env);
    let default_again = shared.bundle(&default_cfg, &env);
    assert!(
        Arc::ptr_eq(&default_bundle, &default_again),
        "default bundle cached on its own fp"
    );
    // Pin the memo to relay's Arc so a non-identity memo key misses here.
    let _ = shared.config(&work, &relay, &env);
    let relay_again = shared.bundle(&relay_cfg, &env);
    assert!(
        Arc::ptr_eq(&relay_bundle, &relay_again),
        "relay bundle must not reuse default's fp"
    );
}

#[test]
fn profile_override_effective_env_matches_baseline() {
    // (a) override "default" with OIR_PROFILE unset still interpolates it.
    let (_cfg_dir, work, env) = fixture_with_config(
        "oir-shared-pre",
        "profkey",
        &config_text("${OIR_PROFILE}", None),
    );
    let shared = Shared::default();
    let default_ov = CliOverrides {
        profile: Some("default".to_owned()),
        ..CliOverrides::default()
    };
    let cfg = shared.config(&work, &default_ov, &env).unwrap();
    let provider = cfg.providers.get("p").unwrap();
    assert_eq!(
        provider.credential,
        Credential::ApiKey("default".to_owned()),
        "override==default must insert OIR_PROFILE into the load env"
    );
    let base = config::load_with(&work, &default_ov, &env).unwrap();
    assert_eq!(cfg.model, base.model);
    // (b) invalid override errors like config::load_with, naming the CLI value.
    let bad = CliOverrides {
        profile: Some("bad name".to_owned()),
        ..CliOverrides::default()
    };
    let mut bad_env = env.clone();
    bad_env.insert("OIR_PROFILE".to_owned(), "also bad".to_owned());
    for env_case in [&env, &bad_env] {
        let got = shared
            .config(&work, &bad, env_case)
            .unwrap_err()
            .to_string();
        let want = config::load_with(&work, &bad, env_case)
            .unwrap_err()
            .to_string();
        assert_eq!(got, want, "error text must match load_with");
        assert!(got.contains("bad name"), "{got}");
    }
    // (c) env OIR_PROFILE=relay + override relay (skip case) still resolves.
    let mut relay_env = env.clone();
    relay_env.insert("OIR_PROFILE".to_owned(), "relay".to_owned());
    let relay_ov = CliOverrides {
        profile: Some("relay".to_owned()),
        ..CliOverrides::default()
    };
    let got = shared.config(&work, &relay_ov, &relay_env).unwrap();
    let want = config::load_with(&work, &relay_ov, &relay_env).unwrap();
    assert_eq!(got.profile, want.profile);
    assert_eq!(
        got.providers.get("p").unwrap().credential,
        Credential::ApiKey("relay".to_owned())
    );
}

fn daemon_env(
    client: &BTreeMap<String, String>,
    profile: Option<&str>,
) -> BTreeMap<String, String> {
    let mut env = client.clone();
    if let Some(p) = profile {
        env.insert("OIR_PROFILE".to_owned(), p.to_owned());
    }
    env.insert("OIR_DAEMON_EAGER".to_owned(), "1".to_owned());
    env
}

fn assert_preload_hit(
    shared: &Shared,
    work: &Path,
    client: &BTreeMap<String, String>,
    process_env: &BTreeMap<String, String>,
    overrides: &CliOverrides,
) {
    let keyed = crate::client::daemon::preload::keying_env(process_env);
    assert!(!keyed.contains_key("OIR_DAEMON_EAGER"));
    shared.preload_config_bundle(work, process_env);
    let (base_pre, bundle_pre) = {
        let st = shared.lock_state();
        assert_eq!(st.configs.len(), 1, "preload caches one base config");
        assert_eq!(st.bundles.len(), 1, "preload caches one bundle");
        (
            st.configs.values().next().cloned().unwrap(),
            st.bundles.values().next().cloned().unwrap(),
        )
    };
    let cfg = shared.config(work, overrides, client).unwrap();
    assert_eq!(
        shared.base_loads(),
        0,
        "config() must hit the preloaded base"
    );
    let base_still = shared
        .lock_state()
        .configs
        .values()
        .any(|c| Arc::ptr_eq(c, &base_pre));
    assert!(base_still, "preloaded base Arc stays cached");
    if overrides == &CliOverrides::default() {
        assert!(
            Arc::ptr_eq(&cfg, &base_pre),
            "config() returns preloaded Arc"
        );
    }
    let client_bundle = shared.bundle(&cfg, client);
    let process_bundle = shared.bundle(&cfg, process_env);
    assert!(
        Arc::ptr_eq(&client_bundle, &bundle_pre),
        "client env hits preloaded bundle"
    );
    assert!(
        Arc::ptr_eq(&process_bundle, &bundle_pre),
        "process env hits preloaded bundle"
    );
}

#[test]
fn preload_hits_client_config_and_bundle() {
    // default profile: daemon env adds only OIR_DAEMON_EAGER.
    let (_cfg_dir, work, client) = fixture("preloaddef");
    let shared = Shared::default();
    let process_env = daemon_env(&client, None);
    assert_preload_hit(
        &shared,
        &work,
        &client,
        &process_env,
        &CliOverrides::default(),
    );
    // client env OIR_PROFILE=relay: daemon inherits it untouched.
    let (_cfg_dir, work, client) = fixture("preloadrelay");
    let mut client_relay = client.clone();
    client_relay.insert("OIR_PROFILE".to_owned(), "relay".to_owned());
    let shared = Shared::default();
    let process_env = daemon_env(&client_relay, None);
    assert_preload_hit(
        &shared,
        &work,
        &client_relay,
        &process_env,
        &CliOverrides::default(),
    );
    // CLI --profile relay: spawn injects OIR_PROFILE=relay into the daemon
    // env; the request's effective_env insertion must hit the same key.
    let (_cfg_dir, work, client) = fixture("preloadcli");
    let shared = Shared::default();
    let process_env = daemon_env(&client, Some("relay"));
    let relay = CliOverrides {
        profile: Some("relay".to_owned()),
        ..CliOverrides::default()
    };
    assert_preload_hit(&shared, &work, &client, &process_env, &relay);
}

fn cache_lens(shared: &Shared) -> (usize, usize, usize) {
    let st = shared.lock_state();
    (st.configs.len(), st.bundles.len(), st.stores.len())
}
#[tokio::test]
async fn spawn_skips_preload_when_legacy_migration_pending() {
    let tree = TempTree::new("oir-shared-pre", "legacyskip");
    let home = tree.home();
    let legacy = home.join(".config").join("oir");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join("config.json"), config_text("k", None)).unwrap();
    let mut env = BTreeMap::from([("HOME".to_string(), home.display().to_string())]);
    env.insert("XDG_CONFIG_HOME".to_string(), String::new());
    let shared = Arc::new(Shared::default());
    spawn_with_env(Arc::clone(&shared), tree.work().to_path_buf(), &env);
    std::thread::sleep(std::time::Duration::from_millis(100));
    let target = home.join(".oir").join("profile").join("default");
    assert!(!target.exists(), "pending migration must stay lazy");
    assert_eq!(cache_lens(&shared), (0, 0, 0));
    // Same tree once the target holds a config: migration is not pending.
    std::fs::create_dir_all(&target).unwrap();
    std::fs::write(target.join("config.json"), config_text("k", None)).unwrap();
    let shared = Arc::new(Shared::default());
    spawn_with_env(Arc::clone(&shared), tree.work().to_path_buf(), &env);
    wait_until(|| cache_lens(&shared) == (1, 1, 1), "preload fills caches").await;
}
#[test]
fn preload_default_store_creates_missing_config_dir() {
    let tree = TempTree::new("oir-shared-pre", "preloaddir");
    let env = BTreeMap::from([("HOME".to_string(), tree.home().display().to_string())]);
    let dir = tree.home().join(".oir").join("profile").join("default");
    assert!(!dir.exists(), "fresh profile dir must not exist yet");
    let shared = Shared::default();
    shared.preload_default_store(&env);
    assert!(dir.is_dir(), "preload must create the config dir");
    let expected = canonical_db(&dir.join("oir.db"));
    {
        let st = shared.lock_state();
        assert_eq!(st.stores.len(), 1, "preload caches the default store");
        assert!(st.stores.contains_key(&expected), "canonical db key");
    }
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    let _store = shared.store(&cfg).unwrap();
    let st = shared.lock_state();
    assert_eq!(st.stores.len(), 1, "store() must hit the preloaded store");
    assert!(st.stores.contains_key(&expected), "no second open");
}
