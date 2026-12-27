use std::path::Path;

use super::super::args::{Cli, Command, SessionCommand, help_text, validate_cli_conflicts};
use super::super::run::resolve_work_dir;
use super::super::turn::ensure_session;
use super::cfg_for;
use crate::kernel::store::{AppendOptions, Store};

fn setup(tag: &str) -> (std::path::PathBuf, Store) {
    let dir = std::env::temp_dir().join(format!("oir-cli-global-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let db = dir.join("oir.db");
    let store = Store::open(&db).expect("open store");
    (dir, store)
}

fn user_texts(store: &Store, sid: &str) -> Vec<String> {
    store
        .head_path(sid)
        .expect("head path")
        .into_iter()
        .filter(|e| e.kind == "user")
        .filter_map(|e| serde_json::from_str::<serde_json::Value>(&e.payload).ok())
        .filter_map(|v| {
            v.get("text")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        })
        .collect()
}

#[test]
fn directory_mode_reuses_session_and_new_creates_fresh() {
    let (dir, mut store) = setup("dir");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let d2 = dir.join("d2");
    let cfg = cfg_for(db.clone(), d1.clone(), None, false);
    let s1 = ensure_session(&mut store, &cfg).expect("dir session");
    assert_eq!(
        store.get_session(&s1).expect("get").expect("info").cwd,
        d1.to_string_lossy()
    );
    assert_eq!(
        ensure_session(&mut store, &cfg).expect("reuse"),
        s1,
        "same directory reuses its session"
    );
    let mut cfg_new = cfg.clone();
    cfg_new.new_session = true;
    let s2 = ensure_session(&mut store, &cfg_new).expect("new dir session");
    assert_ne!(s2, s1, "--new creates a fresh session for this directory");
    assert_eq!(
        ensure_session(&mut store, &cfg).expect("latest after new"),
        s2
    );
    let other = cfg_for(db, d2, None, false);
    let s3 = ensure_session(&mut store, &other).expect("other dir");
    assert_ne!(s3, s2, "another directory gets its own session");
    assert!(
        user_texts(&store, &s3).is_empty(),
        "directory mode adds no cwd message"
    );
}

#[test]
fn global_mode_reuses_across_cwds_and_marks_cwd_change() {
    let (dir, mut store) = setup("global");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let d2 = dir.join("d2");
    let mut cfg = cfg_for(db.clone(), d1.clone(), None, false);
    cfg.global_mode = true;
    assert_eq!(
        ensure_session(&mut store, &cfg).expect("global create"),
        "global"
    );
    assert!(
        user_texts(&store, "global").is_empty(),
        "fresh global has no cwd message"
    );

    let mut cfg2 = cfg.clone();
    cfg2.cwd = d2.clone();
    assert_eq!(
        ensure_session(&mut store, &cfg2).expect("global reuse"),
        "global"
    );
    let texts = user_texts(&store, "global");
    assert_eq!(texts.len(), 1, "{texts:?}");
    let expected = format!(
        "cwd changed: {} → {} (the current working directory is now {})",
        d1.display(),
        d2.display(),
        d2.display()
    );
    assert_eq!(texts[0], expected);
    assert_eq!(
        store.get_session("global").expect("get").expect("info").cwd,
        d2.to_string_lossy()
    );

    // Same cwd twice: idempotent, no second message.
    ensure_session(&mut store, &cfg2).expect("repeat");
    assert_eq!(user_texts(&store, "global").len(), 1);

    // Directory lookup must not pick the global session.
    let dir_cfg = cfg_for(db, d2, None, false);
    let dir_sid = ensure_session(&mut store, &dir_cfg).expect("dir session");
    assert_ne!(dir_sid, "global");
}

#[test]
fn global_new_resets_head_and_pinned_session_creates_or_resumes() {
    let (dir, mut store) = setup("reset");
    let db = dir.join("oir.db");
    let d1 = dir.join("d1");
    let d2 = dir.join("d2");
    let mut cfg = cfg_for(db.clone(), d1.clone(), None, false);
    cfg.global_mode = true;
    ensure_session(&mut store, &cfg).expect("global");
    store
        .append(
            "global",
            "user",
            r#"{"text":"old"}"#,
            AppendOptions::default(),
        )
        .expect("append");
    store.flush().expect("flush");

    let mut reset = cfg.clone();
    reset.cwd = d2.clone();
    reset.new_session = true;
    assert_eq!(ensure_session(&mut store, &reset).expect("reset"), "global");
    assert!(
        store.head_path("global").expect("head").is_empty(),
        "reset clears the head"
    );
    assert_eq!(
        store.get_session("global").expect("get").expect("info").cwd,
        d2.to_string_lossy()
    );

    let pinned = cfg_for(db.clone(), d1.clone(), Some("named-1".to_owned()), false);
    assert_eq!(
        ensure_session(&mut store, &pinned).expect("create with id"),
        "named-1"
    );
    store
        .append(
            "named-1",
            "user",
            r#"{"text":"n1"}"#,
            AppendOptions::default(),
        )
        .expect("append");
    let mut resume = pinned.clone();
    resume.cwd = d2;
    assert_eq!(
        ensure_session(&mut store, &resume).expect("resume"),
        "named-1"
    );
    assert_eq!(
        user_texts(&store, "named-1"),
        vec!["n1".to_owned()],
        "pinned sessions add no cwd message"
    );
}

#[test]
fn parse_new_global_session_and_work_dir_flags() {
    let cli = Cli::try_parse_from(["oir", "-g", "hi"]).expect("parse -g");
    assert!(cli.global);
    assert_eq!(cli.prompt.as_deref(), Some("hi"));
    assert!(validate_cli_conflicts(&cli).is_ok());

    let cli = Cli::try_parse_from(["oir", "--global", "--new", "hi"]).expect("parse global+new");
    assert!(cli.global && cli.new_session);
    assert!(validate_cli_conflicts(&cli).is_ok());

    let cli = Cli::try_parse_from(["oir", "--new", "hi"]).expect("parse new");
    assert!(cli.new_session);
    assert!(validate_cli_conflicts(&cli).is_ok());

    let cli = Cli::try_parse_from(["oir", "--session", "s_1", "hi"]).expect("session value");
    assert_eq!(cli.session.as_deref(), Some("s_1"));
    let cli = Cli::try_parse_from(["oir", "--session=s_2", "hi"]).expect("session inline");
    assert_eq!(cli.session.as_deref(), Some("s_2"));
    assert!(Cli::try_parse_from(["oir", "--session"]).is_err());

    let cli = Cli::try_parse_from(["oir", "--work-dir", "/tmp/wd", "hi"]).expect("work-dir");
    assert_eq!(cli.work_dir.as_deref(), Some(Path::new("/tmp/wd")));
    assert!(validate_cli_conflicts(&cli).is_ok());

    let cli = Cli::try_parse_from(["oir", "--new", "--session", "s_1", "hi"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--new cannot")
    );
    let cli = Cli::try_parse_from(["oir", "-g", "--session", "s_1", "hi"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--global cannot")
    );
    let cli = Cli::try_parse_from(["oir", "-g", "session", "list"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--global can only")
    );
    let cli = Cli::try_parse_from(["oir", "--new", "session", "list"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--new can only")
    );
    let cli = Cli::try_parse_from(["oir", "--work-dir", "/tmp", "session", "list"]).expect("parse");
    assert!(
        validate_cli_conflicts(&cli)
            .unwrap_err()
            .contains("--work-dir can only")
    );

    let help = help_text();
    for needle in [
        "-g, --global",
        "--new",
        "--session <ID>",
        "--work-dir <PATH>",
        "directory mode",
        "global",
    ] {
        assert!(help.contains(needle), "help missing {needle}: {help}");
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
