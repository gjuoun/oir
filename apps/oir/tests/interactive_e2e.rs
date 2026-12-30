//! Real-binary e2e for the default interactive mode: piped stdin turns on one session.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

use std::path::{Path, PathBuf};
use std::process::Stdio;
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
    let root = std::env::temp_dir().join(format!("oir-int-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(root.join("cfg")).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    root
}

fn write_config(root: &Path, base_url: &str) {
    let body = serde_json::json!({
        "model": "m",
        "providers": {"p": {"api": "openai-compatible", "base_url": base_url, "api_key": "k"}},
        "models": {"m": {"provider": "p"}}
    });
    std::fs::write(root.join("cfg").join("config.json"), body.to_string()).unwrap();
}

async fn run_oir(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .current_dir(root.join("work"))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", root)
        .stdin(Stdio::null())
        .output()
        .await
        .expect("run oir")
}

async fn run_interactive(root: &Path, args: &[&str], input: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .current_dir(root.join("work"))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", root)
        .env("COLUMNS", "80")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn oir");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin
        .write_all(input.as_bytes())
        .await
        .expect("write stdin");
    drop(stdin);
    child.wait_with_output().await.expect("wait oir")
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

async fn start_mock() -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let body = read_request(&mut sock).await;
                if body.contains("slow") && !body.contains("again") {
                    seen.lock().unwrap().push(body);
                    tokio::time::sleep(Duration::from_secs(30)).await;
                    return;
                }
                let response = http_response(&reply_for(&body));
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
    let _ = std::fs::remove_dir_all(root);
}

fn session_lines(out: &std::process::Output) -> Vec<String> {
    assert!(out.status.success(), "{out:?}");
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn interactive_piped_reuses_session_and_exits() {
    let root = temp_root("reuse");
    let (base, bodies, server) = start_mock().await;
    write_config(&root, &base);

    let out = run_interactive(&root, &[], "hello\nagain\nexit\n").await;
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.status.code(), Some(0), "exit command exits 0");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("\u{203a} "), "prompt shown: {stdout}");
    assert!(stdout.contains("reply-one"), "{stdout}");
    assert!(stdout.contains("reply-two"), "{stdout}");
    assert_eq!(bodies.lock().unwrap().len(), 2, "one model call per line");

    let lines = session_lines(&run_oir(&root, &["session", "list"]).await);
    assert_eq!(lines.len(), 1, "one session reused across turns: {lines:?}");
    drop(server);
    stop_daemon(&root).await;
}

#[tokio::test]
async fn interactive_initial_prompt_then_loop_eof() {
    let root = temp_root("initial");
    let (base, bodies, server) = start_mock().await;
    write_config(&root, &base);

    let args = ["--model", "m", "--effort", "low", "--fast", "hello"];
    let out = run_interactive(&root, &args, "again\n").await;
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.status.code(), Some(0), "EOF exits 0");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("reply-one"), "initial prompt ran: {stdout}");
    assert!(stdout.contains("reply-two"), "loop line ran: {stdout}");
    assert!(stdout.contains("\u{203a} "), "{stdout}");
    assert_eq!(bodies.lock().unwrap().len(), 2);

    let lines = session_lines(&run_oir(&root, &["session", "list"]).await);
    assert_eq!(lines.len(), 1, "one session reused: {lines:?}");
    drop(server);
    stop_daemon(&root).await;
}

async fn wait_for_bodies(bodies: &Arc<Mutex<Vec<String>>>, n: usize) {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
    while bodies.lock().unwrap().len() < n {
        assert!(
            tokio::time::Instant::now() < deadline,
            "timed out waiting for {n} model calls"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[tokio::test]
async fn interactive_sigint_cancels_running_turn_and_keeps_loop() {
    let root = temp_root("sigint");
    let (base, bodies, server) = start_mock().await;
    write_config(&root, &base);
    let mut child = Command::new(env!("CARGO_BIN_EXE_oir"))
        .current_dir(root.join("work"))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", &root)
        .env("COLUMNS", "80")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn oir");
    let pid = child.id().expect("child pid");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin
        .write_all(b"hello\nslow\n")
        .await
        .expect("write prompts");
    wait_for_bodies(&bodies, 2).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let status = Command::new("kill")
        .args(["-INT", &pid.to_string()])
        .status()
        .await
        .expect("send SIGINT");
    assert!(status.success(), "kill -INT delivered");
    stdin
        .write_all(b"again\nexit\n")
        .await
        .expect("write follow-up");
    let out = tokio::time::timeout(Duration::from_secs(20), child.wait_with_output())
        .await
        .expect("oir exits after exit command")
        .expect("wait oir");
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.status.code(), Some(0), "loop exit is 0 after cancel");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains("cancelled"),
        "cancelled notice printed: {stdout}"
    );
    assert!(stdout.contains("reply-one"), "{stdout}");
    assert!(
        stdout.contains("reply-two"),
        "loop continued after cancel: {stdout}"
    );
    wait_for_bodies(&bodies, 3).await;
    assert_eq!(bodies.lock().unwrap().len(), 3, "one call per turn");
    let lines = session_lines(&run_oir(&root, &["session", "list"]).await);
    assert_eq!(
        lines.len(),
        1,
        "same session reused after cancel: {lines:?}"
    );
    drop(server);
    stop_daemon(&root).await;
}
