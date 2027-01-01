//! Real-binary e2e for the default interactive mode: piped stdin turns on one session.
#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;
#[path = "e2e_support/mod.rs"]
mod support;
use support::{
    command, finish, reply_for, run_oir, start_mock_hold, temp_root, wait_for_bodies, write_config,
};
fn hold_slow(body: &str) -> bool {
    body.contains("slow") && !body.contains("again")
}
fn spawn_piped(root: &Path, args: &[&str]) -> tokio::process::Child {
    command(root, "work", args)
        .env("COLUMNS", "80")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn oir")
}
async fn run_interactive(root: &Path, args: &[&str], input: &str) -> std::process::Output {
    let mut child = spawn_piped(root, args);
    let mut stdin = child.stdin.take().expect("stdin");
    let __c1 = stdin.write_all(input.as_bytes());
    __c1.await.expect("write stdin");
    drop(stdin);
    child.wait_with_output().await.expect("wait oir")
}
fn session_lines(out: &std::process::Output) -> Vec<String> {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}
#[allow(clippy::type_complexity)]
#[tokio::test]
async fn interactive_piped_and_initial_prompt_reuse_session() {
    // (tag, args, stdin, code-0 assert message, required stdout needles)
    let __t2 = &["\u{203a} ", "reply-one", "reply-two"];
    let __t3 = "exit command exits 0";
    let __t0 = &["--model", "m", "--effort", "low", "--fast", "hello"];
    let __t1 = &["reply-one", "reply-two", "\u{203a} "];
    let cases: &[(&str, &[&str], &str, &str, &[&str])] = &[
        ("reuse", &[], "hello\nagain\nexit\n", __t3, __t2),
        ("initial", __t0, "again\n", "EOF exits 0", __t1),
    ];
    for (tag, args, input, code_msg, needles) in cases {
        let root = temp_root(tag);
        let (base, bodies, server) = start_mock_hold(reply_for, hold_slow).await;
        write_config(&root, &base);
        let out = run_interactive(&root, args, input).await;
        assert!(out.status.success(), "{tag}: {out:?}");
        assert_eq!(out.status.code(), Some(0), "{tag}: {code_msg}");
        let stdout = String::from_utf8_lossy(&out.stdout);
        for needle in *needles {
            let __a = stdout.contains(needle);
            assert!(__a, "{tag}: missing {needle:?}: {stdout}");
        }
        let __a = bodies.lock().unwrap().len();
        assert_eq!(__a, 2, "{tag}: one model call per turn");
        let lines = session_lines(&run_oir(&root, &["session", "list"]).await);
        let __a = lines.len();
        assert_eq!(__a, 1, "{tag}: one session reused across turns: {lines:?}");
        drop(server);
        finish(&root).await;
    }
}
#[tokio::test]
async fn interactive_sigint_cancels_running_turn_and_keeps_loop() {
    let root = temp_root("sigint");
    let (base, bodies, server) = start_mock_hold(reply_for, hold_slow).await;
    write_config(&root, &base);
    let mut child = spawn_piped(&root, &[]);
    let pid = child.id().expect("child pid");
    let mut stdin = child.stdin.take().expect("stdin");
    let __c2 = stdin.write_all(b"hello\nslow\n");
    __c2.await.expect("write prompts");
    wait_for_bodies(&bodies, 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let status = Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .status()
        .await
        .expect("send SIGINT");
    assert!(status.success(), "kill -INT delivered");
    let __c3 = stdin.write_all(b"again\nexit\n");
    __c3.await.expect("write follow-up");
    let __c1 = tokio::time::timeout(Duration::from_secs(20), child.wait_with_output());
    let __c2 = __c1.await;
    let __c1 = __c2.expect("oir exits after exit command");
    let out = __c1.expect("wait oir");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.status.code(), Some(0), "loop exit is 0 after cancel");
    let stdout = String::from_utf8_lossy(&out.stdout);
    for needle in ["cancelled", "reply-one", "reply-two"] {
        assert!(stdout.contains(needle), "missing {needle:?}: {stdout}");
    }
    wait_for_bodies(&bodies, 3).await;
    assert_eq!(bodies.lock().unwrap().len(), 3, "one call per turn");
    let lines = session_lines(&run_oir(&root, &["session", "list"]).await);
    let __a = lines.len();
    assert_eq!(__a, 1, "same session reused after cancel: {lines:?}");
    drop(server);
    finish(&root).await;
}
