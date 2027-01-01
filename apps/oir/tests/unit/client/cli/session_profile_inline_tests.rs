use super::resolve_session_profile;
use crate::client::cli::args::{Cli, Command, SessionCommand, validate_cli_conflicts};
use crate::kernel::store::{SessionOptions, Store};
use std::collections::BTreeMap;
fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(args.iter().copied()).expect("parse")
}
#[test]
fn profile_flag_parses_normalizes_and_gates_launch_only() {
    let cli = parse(&["oir", "--profile", "oir-relay", "-p", "hi"]);
    let __a = cli.profile.as_deref();
    assert_eq!(__a, Some("relay"), "oir- prefix stripped");
    assert_eq!(cli.overrides().profile.as_deref(), Some("relay"));
    let __a = validate_cli_conflicts(&cli).is_ok();
    assert!(__a, "launch may carry --profile");
    // continue / steer may not carry --profile: the session row decides.
    for (case, args) in [
        ("continue", &["oir", "--profile", "relay", "-c", "hi"][..]),
        (
            "steer",
            &["oir", "--profile", "relay", "session", "steer", "s_1", "x"][..],
        ),
    ] {
        let cli = parse(args);
        if case == "steer" {
            assert!(
                matches!(
                    cli.command,
                    Some(Command::Session(SessionCommand::Steer { .. }))
                ),
                "{case} parses as steer"
            );
        }
        let err = validate_cli_conflicts(&cli).unwrap_err();
        assert!(err.contains("--profile"), "{case}: {err}");
    }
    assert!(Cli::try_parse_from(["oir", "--profile", "../evil", "hi"]).is_err());
}
#[test]
fn session_profile_resolution_reads_the_session_row() {
    let root = std::env::temp_dir().join(format!("oir-session-profile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let relay_dir = root.join(".oir").join("profile").join("relay");
    std::fs::create_dir_all(&relay_dir).unwrap();
    let sid = {
        let mut store = Store::open(relay_dir.join("oir.db")).unwrap();
        let __c1 = store.create_session("/tmp/work", SessionOptions::default());
        let sid = __c1.unwrap();
        store.set_profile(&sid, "relay").unwrap();
        sid
    };
    let env: BTreeMap<String, String> =
        BTreeMap::from([("HOME".to_string(), root.display().to_string())]);
    let work = std::path::Path::new("/tmp/work");
    // (case, session id arg, cwd arg, expected profile)
    let cases: &[(&str, Option<&str>, Option<&std::path::Path>, &str)] = &[
        ("by-session-id", Some(sid.as_str()), None, "relay"),
        ("by-cwd", None, Some(work), "relay"),
        ("unknown-session", Some("s_nope"), None, "default"),
    ];
    for (case, sess, cwd, want) in cases {
        let __a = resolve_session_profile(&env, None, *sess, *cwd);
        assert_eq!(__a, *want, "{case}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
