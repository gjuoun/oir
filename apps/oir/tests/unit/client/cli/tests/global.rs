use super::super::args::{Command, SessionCommand, help_text};
use super::super::run::resolve_work_dir;
use super::super::turn::ensure_session;
use super::{cfg_for, conflict_err, parse, temp_dir};
use crate::kernel::store::Store;
use std::path::Path;
fn setup(tag: &str) -> (std::path::PathBuf, Store) {
    let dir = temp_dir(&format!("session-{tag}"));
    let store = Store::open(dir.join("oir.db")).expect("open store");
    (dir, store)
}
#[test]
fn session_lifecycle_cases() {
    let (dir, mut store) = setup("default");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let cfg = cfg_for(db.clone(), d1.clone(), None, false);
    let s1 = ensure_session(&mut store, &cfg).expect("first session");
    let __a = &store.get_session(&s1).expect("get").expect("info").cwd;
    let __b = &d1.to_string_lossy();
    assert_eq!(__a, __b);
    let s2 = ensure_session(&mut store, &cfg).expect("second session");
    assert_ne!(s2, s1, "default runs start a new session");
    let s3 = ensure_session(&mut store, &cfg).expect("third session");
    assert_ne!(s3, s2, "default runs never reuse implicitly");
    assert_ne!(s3, s1);
    // continue_last_reuses_latest_for_cwd_and_creates_when_none
    let (dir, mut store) = setup("continue");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let d2 = dir.join("d2");
    // No session for this cwd yet: -c creates one.
    let cfg = cfg_for(db.clone(), d1.clone(), None, true);
    let s1 = ensure_session(&mut store, &cfg).expect("continue creates");
    let __h1 = ensure_session(&mut store, &cfg).expect("continue reuses");
    assert_eq!(
        __h1, s1,
        "-c reuses the most recent session for this directory"
    );
    // A default run creates a newer session; -c then continues that one.
    let fresh = cfg_for(db.clone(), d1.clone(), None, false);
    let s2 = ensure_session(&mut store, &fresh).expect("fresh session");
    assert_ne!(s2, s1);
    let __h2 = ensure_session(&mut store, &cfg).expect("continue latest");
    assert_eq!(__h2, s2, "-c reuses the newest session for this directory");
    // Another directory has its own latest session.
    let other = cfg_for(db, d2, None, true);
    let s3 = ensure_session(&mut store, &other).expect("other dir");
    assert_ne!(s3, s2);
    // pinned_session_creates_or_resumes
    let (dir, mut store) = setup("pinned");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let pinned = cfg_for(db.clone(), d1.clone(), Some("named-1".to_owned()), false);
    let __h3 = ensure_session(&mut store, &pinned).expect("create with id");
    assert_eq!(__h3, "named-1");
    let mut resume = pinned.clone();
    resume.cwd = dir.join("d2");
    let __h4 = ensure_session(&mut store, &resume).expect("resume");
    assert_eq!(__h4, "named-1");
}
#[test]
fn parse_print_continue_session_and_work_dir_flags() {
    let cli = parse(&["oir", "-p", "hi"]);
    assert!(cli.print, "-p sets print");
    assert_eq!(cli.prompt.as_deref(), Some("hi"));
    assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
    for args in [&["oir", "--continue", "hi"][..], &["oir", "-c", "hi"][..]] {
        let cli = parse(args);
        assert!(cli.continue_last, "{args:?} sets continue_last");
        let __a = super::super::args::validate_cli_conflicts(&cli).is_ok();
        assert!(__a, "{args:?} conflicts ok");
    }
    for (args, want) in [
        (&["oir", "--session", "s_1", "hi"][..], "s_1"),
        (&["oir", "--session=s_2", "hi"][..], "s_2"),
        (&["oir", "-s", "s_3", "hi"][..], "s_3"),
    ] {
        let cli = parse(args);
        assert_eq!(cli.session.as_deref(), Some(want), "{args:?}");
        assert!(cli.session_flag, "{args:?} session_flag");
    }
    // --session without an id: new session, flag still recorded.
    let cli = parse(&["oir", "--session"]);
    assert!(cli.session_flag, "bare --session flag");
    assert_eq!(cli.session, None);
    assert!(!cli.print, "bare --session not print");
    let cli = parse(&["oir", "--session", "-p", "hi"]);
    assert!(cli.session_flag, "--session -p flag");
    assert_eq!(cli.session, None);
    assert!(cli.print, "--session -p print");
    assert_eq!(cli.prompt.as_deref(), Some("hi"));
    let cli = parse(&["oir", "-s"]);
    assert!(cli.session_flag, "bare -s flag");
    assert_eq!(cli.session, None);
    let cli = parse(&["oir", "--work-dir", "/tmp/wd", "hi"]);
    assert_eq!(cli.work_dir.as_deref(), Some(Path::new("/tmp/wd")));
    assert!(super::super::args::validate_cli_conflicts(&cli).is_ok());
    // Removed flags do not parse.
    let __t4 = &["oir", "-c", "--session", "s_1", "hi"];
    let __t3 = &["oir", "-c", "session", "list"];
    let __t2 = &["oir", "--session", "s_1", "session", "list"];
    let __t1 = &["oir", "-p", "session", "list"];
    let __t0 = &["oir", "--work-dir", "/tmp", "session", "list"];
    for flag in ["-g", "--global", "--new", "-i", "--interactive"] {
        let __a = super::parse_err(&["oir", flag, "hi"]).contains("unexpected argument");
        assert!(__a, "removed flag {flag} must not parse");
    }
    // (case, args, needle in the conflict error)
    let conflicts: &[(&str, &[&str], &str)] = &[
        ("continue-with-session", __t4, "--continue cannot"),
        ("continue-with-subcommand", __t3, "--continue can only"),
        ("session-with-subcommand", __t2, "--session can only"),
        ("print-with-subcommand", __t1, "--print can only"),
        ("work-dir-with-subcommand", __t0, "--work-dir can only"),
    ];
    for (case, args, needle) in conflicts {
        assert!(conflict_err(args).contains(needle), "{case}: {args:?}");
    }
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
        let __a = !help.contains(removed);
        assert!(__a, "help still lists {removed}: {help}");
    }
    assert!(!help.contains("session new"), "{help}");
    assert!(!help.contains("session continue"), "{help}");
    // session parse keeps only the control subcommands.
    let __a = &parse(&["oir", "session", "list"]).command;
    let __b = &Some(Command::Session(SessionCommand::List));
    assert_eq!(__a, __b);
}
#[test]
fn work_dir_resolution_and_errors() {
    let dir = temp_dir("wd");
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
