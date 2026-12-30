//! Profile selection + legacy migration tests (OIR-191).

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use super::super::load::load_with;
use super::super::{CliOverrides, normalize_profile, profile_from_env};
use super::{TempDir, env_with, write};

fn profile_root(home: &std::path::Path, name: &str) -> PathBuf {
    home.join(".oir").join("profile").join(name)
}

#[test]
fn profile_names_strip_oir_preset_prefix() {
    assert_eq!(normalize_profile("oir-headless").unwrap(), "headless");
    assert_eq!(normalize_profile("oir-relay").unwrap(), "relay");
    assert_eq!(normalize_profile("headless").unwrap(), "headless");
    assert_eq!(normalize_profile("default").unwrap(), "default");
    assert!(normalize_profile("oir-").is_err());
    assert!(normalize_profile("").is_err());
    assert!(normalize_profile("../evil").is_err());
    assert!(normalize_profile("a/b").is_err());
}

#[test]
fn profile_resolution_cli_beats_env_beats_default() {
    let mut env = BTreeMap::new();
    env.insert("OIR_PROFILE".to_owned(), "oir-relay".to_owned());
    assert_eq!(
        profile_from_env(&env, Some("headless")).unwrap(),
        "headless"
    );
    assert_eq!(profile_from_env(&env, None).unwrap(), "relay");
    assert_eq!(profile_from_env(&BTreeMap::new(), None).unwrap(), "default");
}

#[test]
fn profile_config_roots_and_db_follow_selection() {
    let tmp = TempDir::new("profile-roots");
    let home = tmp.0.join("home");
    let xdg = tmp.0.join("xdg");
    let data = tmp.0.join("data");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    let env = env_with(&home, &xdg, &data);

    // Default profile -> ~/.oir/profile/default.
    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert_eq!(cfg.profile, "default");
    assert_eq!(cfg.db, profile_root(&home, "default").join("oir.db"));

    // --profile (preset spelling tolerated) -> ~/.oir/profile/relay.
    let cli = CliOverrides {
        profile: Some("oir-relay".to_owned()),
        ..CliOverrides::default()
    };
    let cfg = load_with(&cwd, &cli, &env).unwrap();
    assert_eq!(cfg.profile, "relay");
    assert_eq!(cfg.db, profile_root(&home, "relay").join("oir.db"));

    // OIR_PROFILE env.
    let mut env2 = env.clone();
    env2.insert("OIR_PROFILE".to_owned(), "headless".to_owned());
    let cfg = load_with(&cwd, &CliOverrides::default(), &env2).unwrap();
    assert_eq!(cfg.profile, "headless");
    assert_eq!(cfg.db, profile_root(&home, "headless").join("oir.db"));

    // OIR_CONFIG_DIR still wins over every profile.
    let cfg_dir = tmp.0.join("explicit");
    fs::create_dir_all(&cfg_dir).unwrap();
    let mut env3 = env2.clone();
    env3.insert("OIR_CONFIG_DIR".to_owned(), cfg_dir.display().to_string());
    let cfg = load_with(&cwd, &cli, &env3).unwrap();
    assert_eq!(cfg.db, cfg_dir.join("oir.db"));
}

#[test]
fn legacy_config_dir_migrates_to_default_profile() {
    let tmp = TempDir::new("profile-migration");
    let home = tmp.0.join("home");
    let legacy = home.join(".config").join("oir");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
    write(&legacy.join("config.json"), r#"{"model": "legacy-model"}"#);
    let env = env_with(&home, &tmp.0.join("xdg"), &tmp.0.join("data"));
    // env_with sets XDG_CONFIG_HOME; legacy under HOME/.config is not
    // the XDG dir, so override it away to exercise the HOME legacy.
    let mut env = env;
    env.insert("XDG_CONFIG_HOME".to_owned(), String::new());

    let cfg = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert_eq!(cfg.model.as_deref(), Some("legacy-model"));
    assert_eq!(cfg.db, profile_root(&home, "default").join("oir.db"));
    assert!(
        profile_root(&home, "default").join("config.json").is_file(),
        "legacy config moved into the default profile root"
    );
    assert!(!legacy.exists(), "legacy dir was renamed away");

    // Second load is stable (no-op migration) and touches nothing
    // outside the temp HOME (OIR-191 rework pin).
    let cfg2 = load_with(&cwd, &CliOverrides::default(), &env).unwrap();
    assert_eq!(cfg2.model.as_deref(), Some("legacy-model"));
    assert_eq!(cfg2.db, cfg.db);
    let moved = fs::read_to_string(profile_root(&home, "default").join("config.json")).unwrap();
    assert_eq!(moved, r#"{"model": "legacy-model"}"#);
    let entries: Vec<String> = fs::read_dir(profile_root(&home, "default"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(entries, vec!["config.json".to_owned()], "{entries:?}");
    assert!(!legacy.exists(), "legacy stays gone after second load");
    assert!(
        !home.join(".config").join("oir").exists(),
        "nothing recreated outside the profile root"
    );
}

#[test]
fn xdg_fallback_only_when_home_unset() {
    let tmp = TempDir::new("profile-xdg-fallback");
    let xdg = tmp.0.join("xdg");
    let cwd = tmp.0.join("project");
    fs::create_dir_all(&cwd).unwrap();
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
