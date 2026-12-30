//! `oir --profile <name> init` path pin (t07): the effective profile
//! selects the config root init writes into, in a temp HOME only.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use super::super::args::Cli;
use super::super::onboard;
use super::super::run::{config_path, run_init_with};

fn temp_home(tag: &str) -> (PathBuf, PathBuf) {
    let root = std::env::temp_dir().join(format!("oir-init-profile-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    let cwd = root.join("project");
    std::fs::create_dir_all(&cwd).expect("create temp project");
    (home, cwd)
}

fn env_for(home: &Path) -> BTreeMap<String, String> {
    // Explicit temp HOME only: never resolve config from the real env.
    BTreeMap::from([("HOME".to_string(), home.display().to_string())])
}

fn cleanup(home: &Path) {
    if let Some(root) = home.parent() {
        let _ = std::fs::remove_dir_all(root);
    }
}

fn init_with_args(home: &Path, cwd: &Path, args: &[&str]) -> ExitCode {
    let cli = Cli::try_parse_from(args).expect("parse init args");
    run_init_with(cwd, &env_for(home), cli.profile.as_deref())
}

#[test]
fn init_with_profile_writes_under_that_profile_only() {
    let (home, cwd) = temp_home("relay");
    let code = init_with_args(&home, &cwd, &["oir", "--profile", "relay", "init"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(
        home.join(".oir/profile/relay/config.json").is_file(),
        "relay init writes the relay profile config"
    );
    assert!(
        !home.join(".oir/profile/default/config.json").exists(),
        "relay init must not write the default profile config"
    );
    cleanup(&home);
}

#[test]
fn init_with_oir_prefixed_profile_lands_in_stripped_profile() {
    let (home, cwd) = temp_home("oir-relay");
    let cli = Cli::try_parse_from(["oir", "--profile", "oir-relay", "init"]).expect("parse");
    assert_eq!(cli.profile.as_deref(), Some("relay"));
    let code = run_init_with(&cwd, &env_for(&home), cli.profile.as_deref());
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(home.join(".oir/profile/relay/config.json").is_file());
    assert!(!home.join(".oir/profile/default/config.json").exists());
    cleanup(&home);
}

#[test]
fn init_without_profile_still_writes_default() {
    let (home, cwd) = temp_home("default");
    let code = init_with_args(&home, &cwd, &["oir", "init"]);
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(home.join(".oir/profile/default/config.json").is_file());
    assert!(!home.join(".oir/profile/relay/config.json").exists());
    cleanup(&home);
}

#[test]
fn init_with_config_dir_env_overrides_profile() {
    let (home, cwd) = temp_home("explicit");
    let explicit = home.parent().expect("temp root").join("explicit-cfg");
    let mut env = env_for(&home);
    env.insert("OIR_CONFIG_DIR".to_string(), explicit.display().to_string());
    let cli = Cli::try_parse_from(["oir", "--profile", "relay", "init"]).expect("parse");
    let code = run_init_with(&cwd, &env, cli.profile.as_deref());
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(
        explicit.join("config.json").is_file(),
        "OIR_CONFIG_DIR wins"
    );
    assert!(!home.join(".oir/profile/relay/config.json").exists());
    cleanup(&home);
}

#[test]
fn config_path_and_guidance_follow_effective_profile() {
    let (home, _cwd) = temp_home("guidance");
    let env = env_for(&home);
    let relay = home.join(".oir/profile/relay/config.json");
    assert_eq!(config_path(&env, Some("relay")).unwrap(), relay);
    // The seam itself strips the oir- preset prefix (parse does too).
    assert_eq!(config_path(&env, Some("oir-relay")).unwrap(), relay);
    assert_eq!(
        config_path(&env, None).unwrap(),
        home.join(".oir/profile/default/config.json")
    );
    let guidance = onboard::guidance(&relay);
    assert!(
        guidance.contains(&relay.display().to_string()),
        "guidance names the profile config path: {guidance}"
    );
    // Invalid profile names keep the existing parse-time validation.
    assert!(Cli::try_parse_from(["oir", "--profile", "../evil", "init"]).is_err());
    cleanup(&home);
}
