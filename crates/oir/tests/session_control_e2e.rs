//! Real-binary e2e: `oir session ...` control commands — list/show/queue/stop,
//! `-c` continue and `--session <id>`.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;

#[path = "session_control_support/mod.rs"]
mod support;
use support::{http_response, reply_for};

fn temp_root(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("oir-e2e-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(root.join("cfg")).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    root
}

fn write_config(root: &Path, base_url: &str) {
    let cfg = root.join("cfg").join("config.json");
    let body = serde_json::json!({"model": "m", "providers": {"p": {"api": "openai-compatible", "base_url": base_url, "api_key": "k"}}, "models": {"m": {"provider": "p"}}});
    std::fs::write(cfg, body.to_string()).unwrap();
}

async fn run_oir(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .current_dir(root.join("work"))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", root)
        .output()
        .await
        .expect("run oir")
}

async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
    let mut buf = Vec::new();
    let mut chunk = [0u8; 4096];
    loop {
        let n = stream.read(&mut chunk).await.unwrap_or(0);
        if n == 0 {
            break;
        }
        buf.extend_from_slice(&chunk[..n]);
        let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&buf[..pos]).to_lowercase();
        let len: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        if buf.len() >= pos + 4 + len {
            break;
        }
    }
    String::from_utf8_lossy(&buf).into_owned()
}

async fn start_mock(
    reply: fn(&str) -> String,
) -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let body = read_request(&mut sock).await;
                let response = http_response(&reply(&body));
                seen.lock().unwrap().push(body);
                let _ = sock.write_all(&response).await;
                let _ = sock.flush().await;
            });
        }
    });
    (format!("http://{addr}/v1"), bodies, task)
}

async fn stop_daemon(root: &Path) {
    let _ = run_oir(root, &["serve", "stop"]).await;
    let _ = std::fs::remove_file(oir::client::daemon::paths::socket_path(&root.join("cfg")));
    let _ = std::fs::remove_dir_all(root);
}

fn result_json(out: &std::process::Output) -> serde_json::Value {
    let line = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(line.trim()).expect("result json")
}

#[tokio::test]
async fn e2e_directory_session_list_show_and_session_flag() {
    let root = temp_root("basic");
    let (base, bodies, server) = start_mock(reply_for).await;
    write_config(&root, &base);

    let out = run_oir(&root, &["-p", "hello", "--output-format", "json"]).await;
    assert!(out.status.success(), "{out:?}");
    let value = result_json(&out);
    assert_eq!(value["type"], "result");
    assert_eq!(value["result"], "reply-one");
    let sid = value["session_id"].as_str().unwrap().to_owned();
    assert!(sid.starts_with("s_"), "directory session id printed: {sid}");

    let out = run_oir(&root, &["session", "list"]).await;
    assert!(out.status.success(), "{out:?}");
    let listed = String::from_utf8_lossy(&out.stdout);
    assert!(listed.contains(&sid), "{listed}");
    assert!(listed.contains("idle"), "{listed}");

    let out = run_oir(&root, &["session", "show", &sid]).await;
    assert!(out.status.success(), "{out:?}");
    let shown = String::from_utf8_lossy(&out.stdout);
    for key in ["id:", "title:", "cwd:", "events:", "state:"] {
        assert!(shown.contains(key), "missing {key} in {shown}");
    }
    assert!(shown.contains("events: 2"), "{shown}");
    assert!(shown.contains("state: idle"), "{shown}");
    assert!(shown.contains("stop_reason: end_turn"), "{shown}");

    // `-c` continues the most recent session for this directory.
    let out = run_oir(&root, &["-c", "-p", "again", "--output-format", "json"]).await;
    assert!(out.status.success(), "{out:?}");
    let value = result_json(&out);
    assert_eq!(value["session_id"], sid);
    assert_eq!(value["result"], "reply-two");

    // --session <id> creates a session with that id, then resumes it.
    let out = run_oir(
        &root,
        &[
            "-p",
            "--session",
            "s_custom",
            "custom one",
            "--output-format",
            "json",
        ],
    )
    .await;
    assert!(out.status.success(), "{out:?}");
    let value = result_json(&out);
    assert_eq!(value["session_id"], "s_custom");
    assert_eq!(value["result"], "reply-custom");
    let out = run_oir(
        &root,
        &[
            "-p",
            "--session",
            "s_custom",
            "again",
            "--output-format",
            "json",
        ],
    )
    .await;
    assert!(out.status.success(), "{out:?}");
    let value = result_json(&out);
    assert_eq!(value["session_id"], "s_custom");
    assert_eq!(value["result"], "reply-two");
    assert_eq!(bodies.lock().unwrap().len(), 4);

    // Removed subcommands are usage errors now.
    for args in [["session", "new"], ["session", "continue"]] {
        let out = run_oir(&root, &args).await;
        assert_eq!(out.status.code(), Some(2), "{args:?}: {out:?}");
    }

    server.abort();
    stop_daemon(&root).await;
}

#[tokio::test]
async fn e2e_queue_idle_starts_detached_turn() {
    let root = temp_root("queue");
    let (base, bodies, server) = start_mock(reply_for).await;
    write_config(&root, &base);

    let out = run_oir(&root, &["-p", "hi", "--output-format", "json"]).await;
    assert!(out.status.success(), "{out:?}");
    let sid = result_json(&out)["session_id"].as_str().unwrap().to_owned();

    let out = run_oir(&root, &["session", "queue", &sid, "queued hi"]).await;
    assert!(out.status.success(), "{out:?}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("queued"), "{stdout}");
    assert!(stdout.contains(&sid), "{stdout}");

    let start = tokio::time::Instant::now();
    loop {
        if bodies
            .lock()
            .unwrap()
            .iter()
            .any(|b| b.contains("queued hi"))
        {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "detached turn did not run"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    loop {
        let out = run_oir(&root, &["session", "show", &sid]).await;
        let shown = String::from_utf8_lossy(&out.stdout);
        if shown.contains("state: idle") && shown.contains("events: 4") {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "detached turn did not settle: {shown}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    server.abort();
    stop_daemon(&root).await;
}

#[tokio::test]
async fn e2e_stop_cancels_running_turn_exit_130() {
    let root = temp_root("stop");
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let server = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let _ = read_request(&mut sock).await;
                let head = b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\n\r\n";
                let _ = sock.write_all(head).await;
                let _ = sock.flush().await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });
    write_config(&root, &format!("http://{addr}/v1"));

    let child = Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(["-p", "wait", "--output-format", "json"])
        .current_dir(root.join("work"))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", &root)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("spawn run");

    let start = tokio::time::Instant::now();
    let id = loop {
        let out = run_oir(&root, &["session", "list"]).await;
        let listed = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = listed.lines().find(|l| l.contains("running"))
            && let Some(id) = line.split_whitespace().next()
        {
            break id.to_owned();
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "never saw running session: {listed}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    };

    let out = run_oir(&root, &["session", "stop", &id]).await;
    assert!(out.status.success(), "{out:?}");
    assert!(String::from_utf8_lossy(&out.stdout).contains("stopped"));

    let output = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .expect("child timed out")
        .expect("child output");
    let code = output.status.code();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let value: serde_json::Value = serde_json::from_str(stdout.trim()).expect("result json");
    assert_eq!(value["stop_reason"], "cancelled");
    assert_eq!(value["is_error"], false);
    assert_eq!(code, Some(130), "cancelled exit code: {code:?}");

    server.abort();
    stop_daemon(&root).await;
}
