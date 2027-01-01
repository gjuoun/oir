//! `oir --profile <name> init` path pin (t07): the effective profile
//! selects the config root init writes into, in a temp HOME only.
use super::super::args::Cli;
use super::super::onboard;
use super::super::run::{config_path, run_init_with};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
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
#[test]
#[allow(clippy::type_complexity)]
fn init_writes_under_effective_profile_only() {
    // (case, tag, args, parsed profile, written profile, unwritten profile)
    let __t3 = &["oir", "--profile", "relay", "init"];
    let __t1 = &["oir", "--profile", "oir-relay", "init"];
    let __t2 = "oir-relay-stripped";
    let __t0 = &["oir", "init"];
    let cases: &[(&str, &str, &[&str], Option<&str>, &str, &str)] = &[
        ("relay", "relay", __t3, Some("relay"), "relay", "default"),
        (__t2, "oir-relay", __t1, Some("relay"), "relay", "default"),
        ("default", "default", __t0, None, "default", "relay"),
    ];
    for (case, tag, args, parsed, written, unwritten) in cases {
        let (home, cwd) = temp_home(tag);
        let cli = Cli::try_parse_from(*args).expect("parse init args");
        assert_eq!(cli.profile.as_deref(), *parsed, "{case} parsed profile");
        let code = run_init_with(&cwd, &env_for(&home), cli.profile.as_deref());
        assert_eq!(code, ExitCode::SUCCESS, "{case} init exit");
        assert!(
            home.join(format!(".oir/profile/{written}/config.json"))
                .is_file(),
            "{case} writes the {written} profile config"
        );
        assert!(
            !home
                .join(format!(".oir/profile/{unwritten}/config.json"))
                .exists(),
            "{case} must not write the {unwritten} profile config"
        );
        cleanup(&home);
    }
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
    let __a = explicit.join("config.json").is_file();
    assert!(__a, "OIR_CONFIG_DIR wins");
    assert!(!home.join(".oir/profile/relay/config.json").exists());
    cleanup(&home);
}
#[test]
fn config_path_and_guidance_follow_effective_profile() {
    let (home, _cwd) = temp_home("guidance");
    let env = env_for(&home);
    let relay = home.join(".oir/profile/relay/config.json");
    // (case, profile arg, expected config path); the seam itself strips
    // the oir- preset prefix (parse does too).
    let __t0 = home.join(".oir/profile/default/config.json");
    let cases: &[(&str, Option<&str>, PathBuf)] = &[
        ("relay", Some("relay"), relay.clone()),
        ("oir-relay", Some("oir-relay"), relay.clone()),
        ("default", None, __t0),
    ];
    for (case, profile, want) in cases {
        assert_eq!(config_path(&env, *profile).unwrap(), *want, "{case}");
    }
    let guidance = onboard::guidance(&relay);
    let __a = guidance.contains(&relay.display().to_string());
    assert!(__a, "guidance names the profile config path: {guidance}");
    // Invalid profile names keep the existing parse-time validation.
    assert!(Cli::try_parse_from(["oir", "--profile", "../evil", "init"]).is_err());
    cleanup(&home);
}
