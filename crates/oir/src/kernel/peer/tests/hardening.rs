//! Hardening tests: cancel-grace deadlock, hostile ACP frames, and
//! transcript file permissions/symlink refusal.

use std::collections::BTreeMap;
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::{fixture_command, record_path};
use crate::kernel::peer::PeerSession;
use crate::kernel::peer::template::{PeerKind, PeerTemplate};

fn template(record: &std::path::Path, mode: &str) -> PeerTemplate {
    let mut env: BTreeMap<String, String> = BTreeMap::new();
    env.insert(
        "FAKE_ACP_RECORD".to_owned(),
        record.to_string_lossy().into_owned(),
    );
    env.insert("FAKE_ACP_MODE".to_owned(), mode.to_owned());
    env.insert("FAKE_ACP_DELAY_MS".to_owned(), "60000".to_owned());
    PeerTemplate {
        name: "agy".to_owned(),
        kind: PeerKind::Acp,
        command: fixture_command(),
        model: None,
        effort: None,
        mode: None,
        description: "fake agy".to_owned(),
        env,
        prompt: "role prompt".to_owned(),
    }
}

fn transcript(tag: &str) -> std::path::PathBuf {
    super::transcript_path(tag)
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_cancel_grace_kills_ignoring_harness_without_deadlock() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("hard-cancel");
    let mut session = PeerSession::start(
        template(&record, "ignore_cancel"),
        &std::env::temp_dir(),
        transcript("hard-cancel-t"),
    )
    .await
    .expect("start");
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
    let log = std::fs::read_to_string(&record).unwrap_or_default();
    assert!(log.contains("session/cancel"), "{log}");
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_bad_json_frame_fails_prompt() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("hard-badjson");
    let mut session = PeerSession::start(
        template(&record, "bad_json"),
        &std::env::temp_dir(),
        transcript("hard-badjson-t"),
    )
    .await
    .expect("start");
    let err = session
        .prompt_task("work", &CancellationToken::new())
        .await
        .expect_err("bad json frame must fail the request");
    assert!(err.contains("invalid JSON"), "{err}");
}

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_oversize_frame_fails_prompt() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("hard-oversize");
    let mut session = PeerSession::start(
        template(&record, "oversize"),
        &std::env::temp_dir(),
        transcript("hard-oversize-t"),
    )
    .await
    .expect("start");
    let err = tokio::time::timeout(
        Duration::from_secs(20),
        session.prompt_task("work", &CancellationToken::new()),
    )
    .await
    .expect("oversize frame must fail promptly")
    .expect_err("oversize frame must fail the request");
    assert!(err.contains("exceeds"), "{err}");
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
    assert_eq!(
        std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // Loose permissions on an existing file are tightened on reopen.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let _ = super::super::job::open_private_append(&path).expect("reopen");
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    // A symlink at the transcript path is refused (O_NOFOLLOW).
    let link = dir.join("peer-link-transcript.jsonl");
    let target = dir.join("target.txt");
    std::fs::write(&target, "x").unwrap();
    std::os::unix::fs::symlink(&target, &link).unwrap();
    assert!(super::super::job::open_private_append(&link).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn peer_oversize_open_frame_aborts_without_newline() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("hard-oversize-open");
    let mut session = PeerSession::start(
        template(&record, "oversize_open"),
        &std::env::temp_dir(),
        transcript("hard-oversize-open-t"),
    )
    .await
    .expect("start");
    let err = tokio::time::timeout(
        Duration::from_secs(20),
        session.prompt_task("work", &CancellationToken::new()),
    )
    .await
    .expect("oversize frame without newline must abort promptly")
    .expect_err("oversize frame must fail the request");
    assert!(err.contains("exceeds"), "{err}");
}

#[cfg(unix)]
#[test]
fn transcript_open_rejects_fifo() {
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

#[tokio::test(flavor = "current_thread")]
#[allow(clippy::await_holding_lock)]
async fn start_with_registers_mcp_servers_and_prompt_stream_forwards_updates() {
    let _gate = crate::kernel::peer::job_test_gate()
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let record = record_path("host-basis");
    let mut tpl = template(&record, "set_model");
    tpl.env
        .insert("FAKE_ACP_DELAY_MS".to_owned(), "0".to_owned());
    let mcp =
        vec![serde_json::json!({"name": "oir", "command": "/bin/true", "args": ["mcp-serve"]})];
    let mut session =
        PeerSession::start_with(tpl, &std::env::temp_dir(), transcript("host-basis-t"), mcp)
            .await
            .expect("start");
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
    let log = std::fs::read_to_string(&record).unwrap_or_default();
    let new_session = log
        .lines()
        .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
        .find(|v| v.get("method").and_then(serde_json::Value::as_str) == Some("session/new"))
        .expect("session/new recorded");
    let servers = new_session
        .pointer("/params/mcpServers")
        .and_then(serde_json::Value::as_array)
        .expect("mcpServers array");
    assert_eq!(servers.len(), 1);
    assert_eq!(
        servers[0].get("name").and_then(serde_json::Value::as_str),
        Some("oir")
    );
}
