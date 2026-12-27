//! Shared helpers for the global/directory session e2e test.
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;

pub(super) fn temp_root(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("oir-gs-{tag}-{}-{nanos}", std::process::id()));
    for sub in ["cfg", "work1", "work2", "work3"] {
        std::fs::create_dir_all(root.join(sub)).unwrap();
    }
    root
}

pub(super) fn write_config(root: &Path, base_url: &str) {
    let body = serde_json::json!({
        "model": "m",
        "providers": {"p": {"api": "openai-compatible", "base_url": base_url, "api_key": "k"}},
        "models": {"m": {"provider": "p"}, "m2": {"provider": "p", "reasoning": true}}
    });
    std::fs::write(root.join("cfg").join("config.json"), body.to_string()).unwrap();
}

pub(super) async fn run_oir(root: &Path, work: &str, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .current_dir(root.join(work))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", root)
        .stdin(std::process::Stdio::null())
        .output()
        .await
        .expect("run oir")
}

pub(super) async fn read_request(stream: &mut tokio::net::TcpStream) -> String {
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

pub(super) fn text_sse(text: &str) -> String {
    let chunks = [
        serde_json::json!({"choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ];
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

pub(super) async fn start_mock() -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let task = tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            let seen = seen.clone();
            tokio::spawn(async move {
                let body = read_request(&mut sock).await;
                let resp_body = text_sse("ok");
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                seen.lock().unwrap().push(body);
                let _ = sock.write_all(response.as_bytes()).await;
                let _ = sock.flush().await;
            });
        }
    });
    (format!("http://{addr}/v1"), bodies, task)
}

pub(super) fn result_json(out: &std::process::Output) -> serde_json::Value {
    assert!(out.status.success(), "{out:?}");
    let line = String::from_utf8_lossy(&out.stdout);
    serde_json::from_str(line.trim()).expect("result json")
}

pub(super) fn session_id(out: &std::process::Output) -> String {
    result_json(out)["session_id"].as_str().unwrap().to_owned()
}

pub(super) async fn stop_daemon(root: &Path) {
    let _ = run_oir(root, "work1", &["serve", "stop"]).await;
    let _ = std::fs::remove_file(oir::client::daemon::paths::socket_path(&root.join("cfg")));
}
