//! Real-binary e2e for session selection (W-31): default `-p` starts a new
//! session each run, `-c` continues the most recent session for the cwd,
//! `--session <id>` resumes or creates with that id, `--session` without an
//! id starts a new session, plus `--work-dir`, `--model`/`--effort`, the
//! updated `--help`, and removed-flag errors.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

#[path = "global_session_support/mod.rs"]
mod support;
use support::*;
#[tokio::test]
async fn e2e_session_selection_default_continue_and_named() {
    let root = temp_root("modes");
    let (base, bodies, server) = start_mock().await;
    write_config(&root, &base);
    let w3 = std::fs::canonicalize(root.join("work3"))
        .unwrap()
        .display()
        .to_string();

    // Default (-p, no -c/-s): every run starts a new session.
    let d1 = session_id(&run_oir(&root, "work1", &["-p", "a", "--output-format", "json"]).await);
    let d2 = session_id(&run_oir(&root, "work1", &["-p", "b", "--output-format", "json"]).await);
    assert_ne!(d2, d1, "default runs create a new session each time");

    // -c/--continue: continues the most recent session for this directory.
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work1",
                &["-p", "-c", "c", "--output-format", "json"]
            )
            .await
        ),
        d2
    );
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work1",
                &["-p", "--continue", "c2", "--output-format", "json"]
            )
            .await
        ),
        d2
    );
    // -c in a directory with no session yet creates one, scoped to that cwd.
    let w2c = session_id(
        &run_oir(
            &root,
            "work2",
            &["-p", "-c", "w2c", "--output-format", "json"],
        )
        .await,
    );
    assert_ne!(w2c, d2);
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work2",
                &["-p", "-c", "w2c2", "--output-format", "json"]
            )
            .await
        ),
        w2c
    );
    // A default run in work2 is still fresh.
    let w2d = session_id(&run_oir(&root, "work2", &["-p", "w2d", "--output-format", "json"]).await);
    assert_ne!(w2d, w2c);

    // --session <id>: create with that id, then resume it (also via = form).
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work1",
                &[
                    "-p",
                    "--session",
                    "named-1",
                    "n1",
                    "--output-format",
                    "json"
                ]
            )
            .await
        ),
        "named-1"
    );
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work1",
                &["-p", "--session=named-1", "n2", "--output-format", "json"]
            )
            .await
        ),
        "named-1"
    );

    // --session without an id: a brand-new session.
    let bare1 = session_id(
        &run_oir(
            &root,
            "work1",
            &["-p", "--session", "--output-format", "json", "bare1"],
        )
        .await,
    );
    assert_ne!(bare1, "named-1");
    assert_ne!(bare1, d2);
    let bare2 = session_id(
        &run_oir(
            &root,
            "work1",
            &["--session", "-p", "bare2", "--output-format", "json"],
        )
        .await,
    );
    assert_ne!(bare2, bare1);
    assert_ne!(bare2, "named-1");

    // --work-dir: session cwd is that directory; missing/file errors exit 2.
    let wd_out = run_oir(
        &root,
        "work1",
        &["-p", "--work-dir", &w3, "wd", "--output-format", "json"],
    )
    .await;
    let wd_sid = session_id(&wd_out);
    let shown = run_oir(&root, "work1", &["session", "show", &wd_sid]).await;
    assert!(
        String::from_utf8_lossy(&shown.stdout).contains(&w3),
        "{shown:?}"
    );
    let missing = run_oir(&root, "work1", &["-p", "--work-dir", "nope", "hi"]).await;
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("does not exist"));
    let file = root.join("afile");
    std::fs::write(&file, "x").unwrap();
    let notdir = run_oir(
        &root,
        "work1",
        &["-p", "--work-dir", file.to_str().unwrap(), "hi"],
    )
    .await;
    assert_eq!(notdir.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&notdir.stderr).contains("not a directory"));

    // --model / --effort in print mode.
    let eff = result_json(
        &run_oir(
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
    assert!(
        last.contains("reasoning_effort") && last.contains("low"),
        "{last}"
    );

    // Removed flags and non-print output formats are exit-2 errors.
    for args in [
        &["-g", "hi"][..],
        &["--global", "hi"][..],
        &["--new", "hi"][..],
        &["-i", "hi"][..],
        &["--interactive", "hi"][..],
    ] {
        let out = run_oir(&root, "work1", args).await;
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }
    let no_print = run_oir(&root, "work1", &["hi", "--output-format", "json"]).await;
    assert_eq!(no_print.status.code(), Some(2), "{no_print:?}");
    let no_print_err = String::from_utf8_lossy(&no_print.stderr);
    assert!(
        no_print_err.contains("--output-format") && no_print_err.contains("--print"),
        "{no_print_err}"
    );
    let no_prompt = run_oir(&root, "work1", &["-p"]).await;
    assert_eq!(no_prompt.status.code(), Some(2), "{no_prompt:?}");

    // Removed subcommands and updated help.
    for args in [["session", "new"], ["session", "continue"]] {
        let out = run_oir(&root, "work1", &args).await;
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
    let help = run_oir(&root, "work1", &["--help"]).await;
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
    for removed in ["-g, --global", "--new", "-i, --interactive"] {
        assert!(
            !help_s.contains(removed),
            "help still lists {removed}: {help_s}"
        );
    }
    assert!(!help_s.contains("session new"), "{help_s}");
    let listed = run_oir(&root, "work1", &["session", "list"]).await;
    assert!(String::from_utf8_lossy(&listed.stdout).contains("named-1"));

    // No fixed-id global session exists any more.
    stop_daemon(&root).await;
    let db = root.join("cfg").join("oir.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    let global_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sessions WHERE id = 'global'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(global_count, 0);
    let cwd_msg_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM events WHERE kind = 'user' AND payload LIKE '%cwd changed:%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(cwd_msg_count, 0);

    server.abort();
    let _ = std::fs::remove_dir_all(&root);
}
