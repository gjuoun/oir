//! Real-binary e2e for session modes (W-24): default directory mode, global
//! mode (`-g`) with cwd-change message, `--new`, `--session <id>`,
//! `--work-dir`, `--model`/`--effort`, and the updated `--help`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

#[path = "global_session_support/mod.rs"]
mod support;
use support::*;
#[tokio::test]
async fn e2e_directory_global_session_flags_and_cwd_message() {
    let root = temp_root("modes");
    let (base, bodies, server) = start_mock().await;
    write_config(&root, &base);
    let w1 = std::fs::canonicalize(root.join("work1"))
        .unwrap()
        .display()
        .to_string();
    let w2 = std::fs::canonicalize(root.join("work2"))
        .unwrap()
        .display()
        .to_string();
    let w3 = std::fs::canonicalize(root.join("work3"))
        .unwrap()
        .display()
        .to_string();

    // Directory mode: same directory reuses, other directory differs, --new fresh.
    let d1 = session_id(&run_oir(&root, "work1", &["a", "--output-format", "json"]).await);
    assert_eq!(
        session_id(&run_oir(&root, "work1", &["b", "--output-format", "json"]).await),
        d1
    );
    let d2 = session_id(&run_oir(&root, "work2", &["c", "--output-format", "json"]).await);
    assert_ne!(d2, d1);
    let dnew =
        session_id(&run_oir(&root, "work1", &["--new", "d", "--output-format", "json"]).await);
    assert_ne!(dnew, d1);
    assert_eq!(
        session_id(&run_oir(&root, "work1", &["e", "--output-format", "json"]).await),
        dnew
    );

    // Global mode: one shared session across directories, cwd-change message once.
    assert_eq!(
        session_id(&run_oir(&root, "work1", &["-g", "g1", "--output-format", "json"]).await),
        "global"
    );
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work2",
                &["--global", "g2", "--output-format", "json"]
            )
            .await
        ),
        "global"
    );
    assert_eq!(
        session_id(&run_oir(&root, "work2", &["-g", "g3", "--output-format", "json"]).await),
        "global"
    );
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work2",
                &["-g", "--new", "g4", "--output-format", "json"]
            )
            .await
        ),
        "global"
    );

    // --session <id>: create with that id, then resume.
    assert_eq!(
        session_id(
            &run_oir(
                &root,
                "work1",
                &["--session", "named-1", "n1", "--output-format", "json"]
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
                &["--session=named-1", "n2", "--output-format", "json"]
            )
            .await
        ),
        "named-1"
    );

    // --work-dir: session cwd is that directory; missing/file errors exit 2.
    let wd_out = run_oir(
        &root,
        "work1",
        &["--work-dir", &w3, "wd", "--output-format", "json"],
    )
    .await;
    let wd_sid = session_id(&wd_out);
    let shown = run_oir(&root, "work1", &["session", "show", &wd_sid]).await;
    assert!(
        String::from_utf8_lossy(&shown.stdout).contains(&w3),
        "{shown:?}"
    );
    let missing = run_oir(&root, "work1", &["--work-dir", "nope", "hi"]).await;
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("does not exist"));
    let file = root.join("afile");
    std::fs::write(&file, "x").unwrap();
    let notdir = run_oir(
        &root,
        "work1",
        &["--work-dir", file.to_str().unwrap(), "hi"],
    )
    .await;
    assert_eq!(notdir.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&notdir.stderr).contains("not a directory"));

    // --model / --effort in global mode.
    let eff = result_json(
        &run_oir(
            &root,
            "work2",
            &[
                "-g",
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

    // Removed subcommands and updated help.
    for args in [["session", "new"], ["session", "continue"]] {
        let out = run_oir(&root, "work1", &args).await;
        assert_eq!(out.status.code(), Some(2), "{args:?}");
    }
    let help = run_oir(&root, "work1", &["--help"]).await;
    assert!(help.status.success());
    let help_s = String::from_utf8_lossy(&help.stdout);
    for needle in [
        "-g, --global",
        "--new",
        "--session <ID>",
        "--work-dir <PATH>",
        "global session",
    ] {
        assert!(help_s.contains(needle), "help missing {needle}: {help_s}");
    }
    assert!(!help_s.contains("session new"), "{help_s}");
    let listed = run_oir(&root, "work1", &["session", "list"]).await;
    assert!(String::from_utf8_lossy(&listed.stdout).contains("global"));

    // Inspect SQLite after stopping the daemon: global cwd-change message and reset.
    stop_daemon(&root).await;
    let db = root.join("cfg").join("oir.db");
    let conn = rusqlite::Connection::open(&db).unwrap();
    let cwd: String = conn
        .query_row("SELECT cwd FROM sessions WHERE id = 'global'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(cwd, w2);
    let mut stmt = conn
        .prepare("SELECT payload FROM events WHERE session_id = 'global' AND kind = 'user'")
        .unwrap();
    let payloads: Vec<String> = stmt
        .query_map([], |r| r.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|r| String::from_utf8_lossy(&r.unwrap()).into_owned())
        .collect();
    let cwd_msgs: Vec<&String> = payloads
        .iter()
        .filter(|p| p.contains("cwd changed:"))
        .collect();
    assert_eq!(cwd_msgs.len(), 1, "{payloads:?}");
    assert!(
        cwd_msgs[0].contains(&w1) && cwd_msgs[0].contains(&w2),
        "{cwd_msgs:?}"
    );
    let g4_parent: Option<String> = conn
        .query_row(
            "SELECT parent_id FROM events WHERE session_id = 'global' AND kind = 'user' AND payload LIKE '%g4%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert!(
        g4_parent.is_none(),
        "reset head must start a new root: {g4_parent:?}"
    );
    let mut dir_stmt = conn
        .prepare("SELECT payload FROM events WHERE session_id = ?1 AND kind = 'user'")
        .unwrap();
    let dir_payloads: Vec<String> = dir_stmt
        .query_map([&d1], |r| r.get::<_, Vec<u8>>(0))
        .unwrap()
        .map(|r| String::from_utf8_lossy(&r.unwrap()).into_owned())
        .collect();
    assert!(
        dir_payloads.iter().all(|p| !p.contains("cwd changed:")),
        "{dir_payloads:?}"
    );

    server.abort();
    let _ = std::fs::remove_dir_all(&root);
}
