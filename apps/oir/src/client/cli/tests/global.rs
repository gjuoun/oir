use std::path::Path;

use super::super::args::{Cli, Command, SessionCommand, help_text, validate_cli_conflicts};
use super::super::run::resolve_work_dir;
use super::super::turn::ensure_session;
use super::cfg_for;
use crate::kernel::store::Store;

fn setup(tag: &str) -> (std::path::PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("oir-cli-session-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let db = dir.join("oir.db");
    let store = Store::open(&db).expect("open store");
    (dir, store)
}

#[test]
fn default_creates_a_fresh_session_each_time() {
    let (dir, mut store) = setup("default");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let cfg = cfg_for(db.clone(), d1.clone(), None, false);
    let s1 = ensure_session(&mut store, &cfg).expect("first session");
    assert_eq!(
        store.get_session(&s1).expect("get").expect("info").cwd,
        d1.to_string_lossy()
    );
    let s2 = ensure_session(&mut store, &cfg).expect("second session");
    assert_ne!(s2, s1, "default runs start a new session");
    let s3 = ensure_session(&mut store, &cfg).expect("third session");
    assert_ne!(s3, s2, "default runs never reuse implicitly");
    assert_ne!(s3, s1);
}

#[test]
fn continue_last_reuses_latest_for_cwd_and_creates_when_none() {
    let (dir, mut store) = setup("continue");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let d2 = dir.join("d2");
    // No session for this cwd yet: -c creates one.
    let cfg = cfg_for(db.clone(), d1.clone(), None, true);
    let s1 = ensure_session(&mut store, &cfg).expect("continue creates");
    assert_eq!(
        ensure_session(&mut store, &cfg).expect("continue reuses"),
        s1,
        "-c reuses the most recent session for this directory"
    );
    // A default run creates a newer session; -c then continues that one.
    let fresh = cfg_for(db.clone(), d1.clone(), None, false);
    let s2 = ensure_session(&mut store, &fresh).expect("fresh session");
    assert_ne!(s2, s1);
    assert_eq!(
        ensure_session(&mut store, &cfg).expect("continue latest"),
        s2,
        "-c reuses the newest session for this directory"
    );
    // Another directory has its own latest session.
    let other = cfg_for(db, d2, None, true);
    let s3 = ensure_session(&mut store, &other).expect("other dir");
    assert_ne!(s3, s2);
}

#[test]
fn pinned_session_creates_or_resumes() {
    let (dir, mut store) = setup("pinned");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let d2 = dir.join("d2");
    let pinned = cfg_for(db.clone(), d1.clone(), Some("named-1".to_owned()), false);
    assert_eq!(
        ensure_session(&mut store, &pinned).expect("create with id"),
        "named-1"
    );
    let mut resume = pinned.clone();
    resume.cwd = d2;
    assert_eq!(
        ensure_session(&mut store, &resume).expect("resume"),
        "named-1"
    );
}

#[test]
fn parse_print_continue_session_and_work_dir_flags() {
    let cli = Cli::try_parse_from(["oir", "-p", "hi"]).expect("parse -p");
    assert!(cli.print);
    assert_eq!(cli.prompt.as_deref(), Some("hi"));
    assert!(validate_cli_conflicts(&cli).is_ok());

    let cli = Cli::try_parse_from(["oir", "--continue", "hi"]).expect("parse --continue");
    assert!(cli.continue_last);
    let cli = Cli::try_parse_from(["oir", "-c", "hi"]).expect("parse -c");
    assert!(cli.continue_last);
    assert!(validate_cli_conflicts(&cli).is_ok());

    let cli = Cli::try_parse_from(["oir", "--session", "s_1", "hi"]).expect("session value");
    assert_eq!(cli.session.as_deref(), Some("s_1"));
    assert!(cli.session_flag);
    let cli = Cli::try_parse_from(["oir", "--session=s_2", "hi"]).expect("session inline");
    assert_eq!(cli.session.as_deref(), Some("s_2"));
    let cli = Cli::try_parse_from(["oir", "-s", "s_3", "hi"]).expect("-s value");
    assert_eq!(cli.session.as_deref(), Some("s_3"));

    // --session without an id: new session, flag still recorded.
    let cli = Cli::try_parse_from(["oir", "--session"]).expect("bare --session");
    assert!(cli.session_flag);
    assert_eq!(cli.session, None);
    assert!(!cli.print);
    let cli = Cli::try_parse_from(["oir", "--session", "-p", "hi"]).expect("--session -p");
    assert!(cli.session_flag);
    assert_eq!(cli.session, None);
    assert!(cli.print);
    assert_eq!(cli.prompt.as_deref(), Some("hi"));
    let cli = Cli::try_parse_from(["oir", "-s"]).expect("bare -s");
    assert!(cli.session_flag);
    assert_eq!(cli.session, None);

    let cli = Cli::try_parse_from(["oir", "--work-dir", "/tmp/wd", "hi"]).expect("work-dir");
    assert_eq!(cli.work_dir.as_deref(), Some(Path::new("/tmp/wd")));
    assert!(validate_cli_conflicts(&cli).is_ok());

    // Removed flags do not parse.
    for flag in ["-g", "--global", "--new", "-i", "--interactive"] {
        assert!(
            Cli::try_parse_from(["oir", flag, "hi"]).is_err(),
            "removed flag {flag} must not parse"
        );
    }

    let cli = Cli::try_parse_from(["oir", "-c", "--session", "s_1", "hi"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--continue cannot")
    );
    let cli = Cli::try_parse_from(["oir", "-c", "session", "list"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--continue can only")
    );
    let cli = Cli::try_parse_from(["oir", "--session", "s_1", "session", "list"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--session can only")
    );
    let cli = Cli::try_parse_from(["oir", "-p", "session", "list"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--print can only")
    );
    let cli = Cli::try_parse_from(["oir", "--work-dir", "/tmp", "session", "list"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--work-dir can only")
    );

    let help = help_text();
    for needle in [
        "-p, --print",
        "-c, --continue",
        "-s, --session [<ID>]",
        "--session <ID>",
        "--work-dir <PATH>",
        "interactive session by default",
        "\u{2713}",
        "\u{203a}",
        "exit",
    ] {
        assert!(help.contains(needle), "help missing {needle}: {help}");
    }
    for removed in [
        "-g, --global",
        "--new",
        "-i, --interactive",
        "global session",
    ] {
        assert!(
            !help.contains(removed),
            "help still lists {removed}: {help}"
        );
    }
    assert!(!help.contains("session new"), "{help}");
    assert!(!help.contains("session continue"), "{help}");
    // session parse keeps only the control subcommands.
    assert_eq!(
        Cli::try_parse_from(["oir", "session", "list"])
            .expect("list")
            .command,
        Some(Command::Session(SessionCommand::List))
    );
}

#[test]
fn work_dir_resolution_and_errors() {
    let dir = std::env::temp_dir().join(format!("oir-cli-wd-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).expect("dir");
    std::fs::write(dir.join("file.txt"), "x").expect("file");

    let resolved = resolve_work_dir(&dir, Path::new("sub")).expect("relative dir");
    assert_eq!(resolved, dir.join("sub"));
    let abs = resolve_work_dir(&dir, &dir).expect("abs dir");
    assert_eq!(abs, dir);
    assert!(resolve_work_dir(&dir, Path::new("missing")).is_err());
    assert!(resolve_work_dir(&dir, Path::new("file.txt")).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
