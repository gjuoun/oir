//! Shared mock HTTP response helpers for the session control e2e test.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::process::Command;

pub(super) fn http_response(body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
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

pub(super) fn reply_for(body: &str) -> String {
    if body.contains("again") {
        text_sse("reply-two")
    } else if body.contains("queued hi") {
        text_sse("reply-queued")
    } else if body.contains("custom") {
        text_sse("reply-custom")
    } else {
        text_sse("reply-one")
    }
}

/// One agent_prompt tool-call reply (argued in two deltas like a real
/// provider stream) for delegation e2e flows.
pub(super) fn agent_prompt_sse() -> String {
    let args = serde_json::json!({"preset": "worker", "task": "find x"}).to_string();
    let (h1, t1) = args.split_at(args.len() / 2);
    let chunks = [
        serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_a","type":"function","function":{"name":"agent_prompt","arguments":h1}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":t1}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ];
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}

/// Routed replies for the child-session refusal e2e: child requests
/// (active_agent marker) report; the first parent request delegates;
/// later parent requests finish.
pub(super) fn delegate_reply(body: &str) -> String {
    if body.contains("<active_agent") {
        text_sse("CHILD REPORT")
    } else if body.contains("Started background subagent job") {
        text_sse("PARENT DONE")
    } else if body.contains("delegate child") {
        agent_prompt_sse()
    } else {
        text_sse("PARENT DONE")
    }
}

pub(super) fn temp_root(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("oir-e2e-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(root.join("cfg")).unwrap();
    std::fs::create_dir_all(root.join("work")).unwrap();
    root
}

pub(super) fn write_config(root: &Path, base_url: &str) {
    let cfg = root.join("cfg").join("config.json");
    let body = serde_json::json!({"model": "m", "providers": {"p": {"api": "openai-compatible", "base_url": base_url, "api_key": "k"}}, "models": {"m": {"provider": "p"}}});
    std::fs::write(cfg, body.to_string()).unwrap();
}

pub(super) async fn run_oir(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_oir"))
        .args(args)
        .current_dir(root.join("work"))
        .env("OIR_CONFIG_DIR", root.join("cfg"))
        .env("HOME", root)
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

pub(super) async fn start_mock(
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

pub(super) async fn stop_daemon(root: &Path) {
    let _ = run_oir(root, &["serve", "stop"]).await;
    let _ = std::fs::remove_file(oir::client::daemon::paths::socket_path(&root.join("cfg")));
    let _ = std::fs::remove_dir_all(root);
}

pub(super) fn result_json(out: &std::process::Output) -> serde_json::Value {
    // Wake turns emit one Result line per turn (OIR-179); the last
    // line is the final turn's result.
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .expect("result line");
    serde_json::from_str(line).expect("result json")
}
