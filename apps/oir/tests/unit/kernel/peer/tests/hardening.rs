//! Hardening tests: cancel-grace deadlock, hostile ACP frames, and
use super::{mode_template, read_record, record_path, start_peer};
use std::time::Duration;
use tokio_util::sync::CancellationToken;
const DELAY: &[(&str, &str)] = &[("FAKE_ACP_DELAY_MS", "60000")];
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_cancel_grace_kills_ignoring_harness_without_deadlock() {
    let _gate = super::job_gate("gate");
    let record = record_path("hard-cancel");
    let __a0 = mode_template(&record, "ignore_cancel", DELAY);
    let mut session = start_peer(__a0, "hard-cancel-t").await.expect("start");
    super::super::session::set_cancel_grace_ms(120);
    let cancel = CancellationToken::new();
    let killer = cancel.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(80)).await;
        killer.cancel();
    });
    let out = tokio::time::timeout(Duration::from_secs(5), session.prompt_task("work", &cancel))
        .await
        .expect("cancel grace deadlocked")
        .expect("prompt_task");
    super::super::session::set_cancel_grace_ms(10_000);
    assert_eq!(out.status, "cancelled");
    let log = read_record(&record);
    assert!(log.contains("session/cancel"), "{log}");
    let record = record_path("stream-updates");
    let tpl = mode_template(&record, "set_model", &[]);
    let mut session = start_peer(tpl, "stream-updates-t").await.expect("start");
    let mut seen: Vec<String> = Vec::new();
    let cancel = CancellationToken::new();
    let out = session
        .prompt_task_stream("work", &cancel, &mut |update: &serde_json::Value| {
            if let Some(text) = update
                .pointer("/params/update/content/text")
                .and_then(serde_json::Value::as_str)
            {
                seen.push(text.to_owned());
            }
        })
        .await
        .expect("prompt");
    assert_eq!(out.status, "completed");
    assert!(seen.iter().any(|t| t == "FAKE-REPORT:"), "{seen:?}");
    assert!(seen.iter().any(|t| t == "work"), "{seen:?}");
}
/// Hostile fake-ACP frames fail the prompt promptly: bad JSON and both
/// oversize variants (with and without a trailing newline).
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_hostile_frames_fail_prompt() {
    for (mode, needle, label) in [
        (
            "bad_json",
            "invalid JSON",
            "bad json frame must fail the request",
        ),
        (
            "oversize",
            "exceeds",
            "oversize frame must fail the request",
        ),
        (
            "oversize_open",
            "exceeds",
            "oversize frame must fail the request",
        ),
    ] {
        let _gate = super::job_gate("gate");
        let record = record_path(&format!("hard-{mode}"));
        let mut session = start_peer(
            mode_template(&record, mode, DELAY),
            &format!("hard-{mode}-t"),
        )
        .await
        .expect("start");
        let prompt = tokio::time::timeout(
            Duration::from_secs(20),
            session.prompt_task("work", &CancellationToken::new()),
        )
        .await
        .unwrap_or_else(|_| panic!("{mode}: frame must fail promptly"))
        .expect_err(label);
        assert!(prompt.contains(needle), "{mode}: {prompt}");
    }
}
#[cfg(unix)]
#[test]
fn transcript_open_is_private_and_rejects_symlinks() {
    use std::os::unix::fs::PermissionsExt as _;
    let dir = std::env::temp_dir().join(format!("oir-peer-tx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("peer-s_tx-transcript.jsonl");
    let file = super::super::job::open_private_append(&path).expect("open");
    drop(file);
    let mode = |p: &std::path::Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir), 0o700);
    assert_eq!(mode(&path), 0o600);
    // Loose permissions on an existing file are tightened on reopen.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _ = super::super::job::open_private_append(&path).expect("reopen");
    assert_eq!(mode(&path), 0o600);
    // A symlink at the transcript path is refused (O_NOFOLLOW).
    let link = dir.join("peer-link-transcript.jsonl");
    let target = dir.join("target.txt");
    std::fs::write(&target, "x").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(super::super::job::open_private_append(&link).is_none());
    let _ = std::fs::remove_dir_all(&dir);
    let dir = std::env::temp_dir().join(format!("oir-peer-fifo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("peer-fifo-transcript.jsonl");
    let ok = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .is_ok_and(|s| s.success());
    if ok {
        assert!(super::super::job::open_private_append(&path).is_none());
    }
    let _ = std::fs::remove_dir_all(&dir);
}
#[cfg(unix)]
#[test]
fn template_loader_rejects_oversized_and_fifo_files() {
    let dir = std::env::temp_dir().join(format!("oir-peer-big-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("big.md"), vec![b'x'; 1024 * 1024 + 1]).unwrap();
    let fifo_ok = std::process::Command::new("mkfifo")
        .arg(dir.join("pipe.md"))
        .status()
        .is_ok_and(|s| s.success());
    let load = super::super::load_peer_templates(None, &dir);
    assert_eq!(load.templates.len(), 0);
    let big = load
        .errors
        .iter()
        .find(|e| e.name == "big")
        .expect("big error");
    assert!(big.message.contains("larger than"), "{}", big.message);
    if fifo_ok {
        let pipe = load
            .errors
            .iter()
            .find(|e| e.name == "pipe")
            .expect("pipe error");
        assert!(pipe.message.contains("regular file"), "{}", pipe.message);
    }
    let _ = std::fs::remove_dir_all(&dir);
}
