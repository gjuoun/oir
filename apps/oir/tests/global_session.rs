//! Real-binary e2e for session selection (W-31): default `-p` starts a new
//! session each run, `-c` continues the most recent session for the cwd,
//! `--session <id>` resumes or creates with that id, `--session` without an
//! id starts a new session, plus `--work-dir`, `--model`/`--effort`, the
//! updated `--help`, and removed-flag errors.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]
#[path = "e2e_support/mod.rs"]
mod support;
use support::*;
#[tokio::test]
async fn e2e_session_selection_default_continue_and_named() {
    let root = temp_root_subs("modes", &["cfg", "work", "work1", "work2", "work3"]);
    let (base, bodies, server) = start_mock(ok_reply).await;
    write_config_m2(&root, &base);
    let __c1 = std::fs::canonicalize(root.join("work3")).unwrap();
    let w3 = __c1.display().to_string();
    // Default (-p, no -c/-s): every run starts a new session.
    let d1 = sess(&root, "work1", &["-p", "a", "--output-format", "json"]).await;
    let d2 = sess(&root, "work1", &["-p", "b", "--output-format", "json"]).await;
    assert_ne!(d2, d1, "default runs create a new session each time");
    // -c/--continue: continues the most recent session for this directory.
    for flag in ["-c", "--continue"] {
        assert_eq!(sess_flag(&root, "work1", flag, "c").await, d2, "{flag}");
    }
    // -c in a directory with no session yet creates one, scoped to that cwd.
    let w2c = sess_flag(&root, "work2", "-c", "w2c").await;
    assert_ne!(w2c, d2);
    assert_eq!(sess_flag(&root, "work2", "-c", "w2c2").await, w2c);
    // A default run in work2 is still fresh.
    let w2d = sess(&root, "work2", &["-p", "w2d", "--output-format", "json"]).await;
    assert_ne!(w2d, w2c);
    // --session <id>: create with that id, then resume it (also via = form).
    for args in [
        &[
            "-p",
            "--session",
            "named-1",
            "n1",
            "--output-format",
            "json",
        ][..],
        &["-p", "--session=named-1", "n2", "--output-format", "json"][..],
    ] {
        assert_eq!(sess(&root, "work1", args).await, "named-1", "{args:?}");
    }
    // --session without an id: a brand-new session.
    let bare1 = sess(
        &root,
        "work1",
        &["-p", "--session", "--output-format", "json", "bare1"],
    )
    .await;
    assert_ne!(bare1, "named-1");
    assert_ne!(bare1, d2);
    let __a0 = &["--session", "-p", "bare2", "--output-format", "json"];
    let bare2 = sess(&root, "work1", __a0).await;
    assert_ne!(bare2, bare1);
    assert_ne!(bare2, "named-1");
    // --work-dir: session cwd is that directory; missing/file errors exit 2.
    let __a0 = &["-p", "--work-dir", &w3, "wd", "--output-format", "json"];
    let wd_out = run_oir_w(&root, "work1", __a0).await;
    let wd_sid = session_id(&wd_out);
    let shown = run_oir_w(&root, "work1", &["session", "show", &wd_sid]).await;
    let __a = String::from_utf8_lossy(&shown.stdout).contains(&w3);
    assert!(__a, "{shown:?}");
    let missing = run_oir_w(&root, "work1", &["-p", "--work-dir", "nope", "hi"]).await;
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("does not exist"));
    let file = root.join("afile");
    std::fs::write(&file, "x").unwrap();
    let notdir = run_oir_w(
        &root,
        "work1",
        &["-p", "--work-dir", file.to_str().unwrap(), "hi"],
    )
    .await;
    assert_eq!(notdir.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&notdir.stderr).contains("not a directory"));
    // --model / --effort in print mode.
    let eff = result_json(
        &run_oir_w(
            &root,
            "work2",
            &[
                "-p",
                "--model",
                "m2",
                "--effort",
                "low",
                "eff",
                "--output-format",
                "json",
            ],
        )
        .await,
    );
    assert_eq!(eff["model"], "m2");
    let last = bodies.lock().unwrap().last().cloned().unwrap_or_default();
    let __a = last.contains("reasoning_effort") && last.contains("low");
    assert!(__a, "{last}");
    // Removed flags and non-print output formats are exit-2 errors.
    for args in [
        &["-g", "hi"][..],
        &["--global", "hi"][..],
        &["--new", "hi"][..],
        &["-i", "hi"][..],
        &["--interactive", "hi"][..],
        &["session", "new"][..],
        &["session", "continue"][..],
    ] {
        let out = run_oir_w(&root, "work1", args).await;
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
    let no_print = run_oir_w(&root, "work1", &["hi", "--output-format", "json"]).await;
    assert_eq!(no_print.status.code(), Some(2), "{no_print:?}");
    let no_print_err = String::from_utf8_lossy(&no_print.stderr);
    let __a = no_print_err.contains("--output-format") && no_print_err.contains("--print");
    assert!(__a, "{no_print_err}");
    let no_prompt = run_oir_w(&root, "work1", &["-p"]).await;
    assert_eq!(no_prompt.status.code(), Some(2), "{no_prompt:?}");
    // Updated help.
    let help = run_oir_w(&root, "work1", &["--help"]).await;
    assert!(help.status.success());
    let help_s = String::from_utf8_lossy(&help.stdout);
    for needle in [
        "-p, --print",
        "-c, --continue",
        "-s, --session [<ID>]",
        "--session <ID>",
        "--work-dir <PATH>",
        "interactive session by default",
    ] {
        assert!(help_s.contains(needle), "help missing {needle}: {help_s}");
    }
    for removed in ["-g, --global", "--new", "-i, --interactive", "session new"] {
        let __a = !help_s.contains(removed);
        assert!(__a, "help still lists {removed}: {help_s}");
    }
    let listed = run_oir_w(&root, "work1", &["session", "list"]).await;
    assert!(String::from_utf8_lossy(&listed.stdout).contains("named-1"));
    // No fixed-id global session exists any more.
    stop_daemon(&root).await;
    let db = root.join("cfg").join("oir.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    for (label, sql) in [
        (
            "global session count",
            "SELECT COUNT(*) FROM sessions WHERE id = 'global'",
        ),
        (
            "cwd changed count",
            "SELECT COUNT(*) FROM events WHERE kind = 'user' AND payload LIKE '%cwd changed:%'",
        ),
    ] {
        let count: i64 = conn.query_row(sql, [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0, "{label}");
    }
    server.abort();
    let _ = std::fs::remove_dir_all(&root);
}
