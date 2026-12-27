//! DaemonOirHost: a type-oir peer turn runs a real session turn in the
//! daemon (template model override applied, usage reported external).

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio_util::sync::CancellationToken;

use super::super::peer_host::DaemonOirHost;
use super::super::shared::Shared;
use super::super::test_support::TempTree;
use crate::kernel::config::CliOverrides;
use crate::kernel::peer::{OirHost, OirTurnRequest};
use crate::kernel::store::SessionOptions;

fn read_body(stream: &mut TcpStream) -> String {
    let mut buf = [0u8; 8192];
    let mut seen = Vec::new();
    loop {
        match stream.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                seen.extend_from_slice(&buf[..n]);
                if let Some(pos) = seen.windows(4).position(|w| w == b"\r\n\r\n") {
                    let headers = String::from_utf8_lossy(&seen[..pos]).to_ascii_lowercase();
                    let len = headers
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if seen.len() - (pos + 4) >= len {
                        break;
                    }
                }
            }
        }
    }
    String::from_utf8_lossy(&seen).into_owned()
}

/// Minimal SSE server: one text reply per request, recording bodies.
fn mock_sse(text: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let text = text.to_owned();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&bodies);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let body = read_body(&mut stream);
            seen.lock().expect("bodies").push(body);
            let c1 = serde_json::json!({
                "id": "t", "model": "m/two",
                "choices": [{"delta": {"role": "assistant", "content": text.as_str()}, "finish_reason": null}],
                "usage": null
            });
            let c2 = serde_json::json!({
                "id": "t", "model": "m/two",
                "choices": [{"delta": {}, "finish_reason": "stop"}], "usage": null
            });
            let c3 = serde_json::json!({
                "id": "t", "model": "m/two", "choices": [],
                "usage": {"prompt_tokens": 3, "completion_tokens": 2}
            });
            let out = format!("data: {c1}\n\ndata: {c2}\n\ndata: {c3}\n\ndata: [DONE]\n\n");
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                out.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(out.as_bytes());
            let _ = stream.flush();
        }
    });
    (port, bodies)
}

#[tokio::test]
async fn oir_peer_turn_runs_with_model_override() {
    let tree = TempTree::new("oir-peer-host", "turn");
    let (port, bodies) = mock_sse("peer answer");
    let cfg = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": format!("http://127.0.0.1:{port}/v1"), "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}, "m/two": {"provider": "p"}}
    });
    std::fs::write(tree.cfg().join("config.json"), cfg.to_string()).expect("config");
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_owned(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_owned(), tree.home().display().to_string()),
    ]);
    let shared = Arc::new(Shared::default());
    let base = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .expect("config");
    if let Some(parent) = base.db.parent() {
        std::fs::create_dir_all(parent).expect("db dir");
    }
    let mut store = shared.store(&base).expect("store");
    store
        .create_session(
            &tree.work().to_string_lossy(),
            SessionOptions {
                id: Some("s_peer1".to_owned()),
                agent: "peer:deep".to_owned(),
                title: "peer deep".to_owned(),
                ..SessionOptions::default()
            },
        )
        .expect("peer session");
    let host = DaemonOirHost::with_env(Arc::clone(&shared), env);
    let request = OirTurnRequest {
        cwd: tree.work().to_path_buf(),
        session_id: "s_peer1".to_owned(),
        model: Some("m/two".to_owned()),
        effort: None,
        prompt: "you review diffs\n\ndo the review".to_owned(),
    };
    let outcome = host
        .run_turn(request, CancellationToken::new())
        .await
        .expect("peer turn");
    assert_eq!(outcome.status, "completed");
    assert_eq!(outcome.report, "peer answer");
    assert_eq!(outcome.session_id, "s_peer1");
    assert_eq!(outcome.usage["external"], true);
    assert_eq!(outcome.usage["output_tokens"], 2);
    assert_eq!(outcome.transcript.len(), 2);
    {
        let bodies = bodies.lock().expect("bodies");
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0].contains("\"model\":\"m/two\""), "{}", bodies[0]);
    }
    let events = store.head_path("s_peer1").expect("events");
    assert!(events.iter().any(|e| e.kind == "assistant"), "{events:?}");
    assert!(!host.steer("s_peer1", "late").expect("steer"));
}
