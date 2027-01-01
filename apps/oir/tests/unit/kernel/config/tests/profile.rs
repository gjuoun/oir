use super::super::load::load_with;
use super::super::{CliOverrides, legacy_migration_pending, normalize_profile, profile_from_env};
use super::write;
use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
fn profile_root(home: &std::path::Path, name: &str) -> PathBuf {
    home.join(".oir").join("profile").join(name)
}
#[test]
fn profile_names_strip_oir_preset_prefix() {
    for (raw, want) in [
        ("oir-headless", "headless"),
        ("oir-relay", "relay"),
        ("headless", "headless"),
        ("default", "default"),
    ] {
        assert_eq!(normalize_profile(raw).unwrap(), want, "{raw}");
    }
    for bad in ["oir-", "", "../evil", "a/b"] {
        assert!(normalize_profile(bad).is_err(), "{bad}");
    }
    let mut env = BTreeMap::new();
    env.insert("OIR_PROFILE".to_owned(), "oir-relay".to_owned());
    let __a = profile_from_env(&env, Some("headless")).unwrap();
    assert_eq!(__a, "headless");
    assert_eq!(profile_from_env(&env, None).unwrap(), "relay");
    assert_eq!(profile_from_env(&BTreeMap::new(), None).unwrap(), "default");
}
#[test]
fn profile_config_roots_and_db_follow_selection() {
    let (tmp, home, _x, _d, cwd, env) = super::tree("profile-roots").expect("create tree");
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert_eq!(cfg.profile, "default");
    assert_eq!(cfg.db, profile_root(&home, "default").join("oir.db"));
    let cli = CliOverrides {
        profile: Some("oir-relay".to_owned()),
        ..CliOverrides::default()
    };
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.profile, "relay");
    assert_eq!(cfg.db, profile_root(&home, "relay").join("oir.db"));
    let mut env2 = env.clone();
    env2.insert("OIR_PROFILE".to_owned(), "headless".to_owned());
    let cfg = load_with(&cwd, &CliOverrides::default(), &env2).unwrap();
    assert_eq!(cfg.profile, "headless");
    assert_eq!(cfg.db, profile_root(&home, "headless").join("oir.db"));
    let cfg_dir = tmp.0.join("explicit");
    fs::create_dir_all(&cfg_dir).unwrap();
    let mut env3 = env2.clone();
    env3.insert("OIR_CONFIG_DIR".to_owned(), cfg_dir.display().to_string());
    let cfg = load_with(&cwd, &cli, &env3).unwrap();
    assert_eq!(cfg.db, cfg_dir.join("oir.db"));
}
#[test]
fn legacy_config_dir_migrates_to_default_profile() {
    let (_tmp, home, _x, _d, cwd, mut env) = super::tree("profile-migration").expect("create tree");
    let legacy = home.join(".config").join("oir");
    write(&legacy.join("config.json"), r#"{"model": "legacy-model"}"#);
    env.insert("XDG_CONFIG_HOME".to_owned(), String::new());
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("legacy-model"));
    assert_eq!(cfg.db, profile_root(&home, "default").join("oir.db"));
    let moved_path = profile_root(&home, "default").join("config.json");
    let __a = moved_path.is_file();
    assert!(__a, "legacy config moved into the default profile root");
    assert!(!legacy.exists(), "legacy dir was renamed away");
    let cfg2 = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert_eq!(cfg2.model.as_deref(), Some("legacy-model"));
    assert_eq!(cfg2.db, cfg.db);
    let moved = fs::read_to_string(&moved_path).unwrap();
    assert_eq!(moved, r#"{"model": "legacy-model"}"#);
    let __c1 = fs::read_dir(profile_root(&home, "default"));
    let __c2 = __c1.unwrap().flatten();
    let __c3 = __c2.map(|e| e.file_name().to_string_lossy().into_owned());
    let entries: Vec<String> = __c3.collect();
    assert_eq!(entries, vec!["config.json".to_owned()], "{entries:?}");
    assert!(!legacy.exists(), "legacy stays gone after second load");
    let __a = !home.join(".config").join("oir").exists();
    assert!(__a, "nothing recreated outside the profile root");
}
#[test]
fn legacy_migration_pending_env_and_target_cases() {
    let (tmp, home, _x, _d, _cwd, mut env) = super::tree("profile-pending").expect("create tree");
    env.insert("XDG_CONFIG_HOME".to_owned(), String::new());
    let legacy = home.join(".config").join("oir");
    let target = profile_root(&home, "default");
    assert!(!legacy_migration_pending(&env), "no legacy dir -> false");
    write(&legacy.join("config.json"), r#"{"model": "legacy-model"}"#);
    assert!(
        legacy_migration_pending(&env),
        "legacy dir, empty target -> true"
    );
    let mut empty_dir = env.clone();
    empty_dir.insert("OIR_CONFIG_DIR".to_owned(), String::new());
    assert!(legacy_migration_pending(&empty_dir), "empty dir -> true");
    let mut explicit = env.clone();
    explicit.insert(
        "OIR_CONFIG_DIR".to_owned(),
        tmp.0.join("explicit").display().to_string(),
    );
    assert!(
        !legacy_migration_pending(&explicit),
        "OIR_CONFIG_DIR -> false"
    );
    let mut relay = env.clone();
    relay.insert("OIR_PROFILE".to_owned(), "relay".to_owned());
    assert!(
        !legacy_migration_pending(&relay),
        "non-default profile -> false"
    );
    let mut bad = env.clone();
    bad.insert("OIR_PROFILE".to_owned(), "bad name".to_owned());
    assert!(legacy_migration_pending(&bad), "invalid profile stays lazy");
    write(&target.join("config.json"), "{}");
    assert!(
        !legacy_migration_pending(&env),
        "target config.json -> false"
    );
    fs::remove_file(target.join("config.json")).unwrap();
    write(&target.join("oir.db"), "");
    assert!(!legacy_migration_pending(&env), "target oir.db -> false");
    fs::remove_file(target.join("oir.db")).unwrap();
    let mut xdg = env.clone();
    let xdg_dir = tmp.0.join("xdg-pending");
    xdg.insert("XDG_CONFIG_HOME".to_owned(), xdg_dir.display().to_string());
    assert!(
        !legacy_migration_pending(&xdg),
        "no legacy under XDG -> false"
    );
    write(&xdg_dir.join("oir").join("config.json"), "{}");
    assert!(legacy_migration_pending(&xdg), "XDG legacy dir -> true");
    assert!(legacy_migration_pending(&env), "HOME legacy still pending");
    // HOME unset: target is $XDG_CONFIG_HOME/oir == legacy (empty dir).
    let mut same = env.clone();
    same.remove("HOME");
    let xdg_same = tmp.0.join("same");
    fs::create_dir_all(xdg_same.join("oir")).unwrap();
    same.insert("XDG_CONFIG_HOME".to_owned(), xdg_same.display().to_string());
    assert!(!legacy_migration_pending(&same), "legacy == target");
}
#[test]
fn xdg_fallback_only_when_home_unset() {
    let (tmp, _home, _x, _d, cwd, _env) = super::tree("profile-xdg-fallback").expect("create tree");
    let xdg = tmp.0.join("xdg");
    let mut env = BTreeMap::new();
    env.insert("XDG_CONFIG_HOME".to_owned(), xdg.display().to_string());
    write(
        &xdg.join("oir").join("config.json"),
        r#"{"model": "xdg-model"}"#,
    );
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("xdg-model"));
    assert_eq!(cfg.db, xdg.join("oir").join("oir.db"));
}
