//! Control-request detached wakes: an idle queue/steer on a plain
//! session starts a normal oir turn on a detached task.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::{CliOverrides, Config};
use crate::kernel::store::SessionOptions;

pub(super) struct Fixture {
    pub(super) tree: TempTree,
    pub(super) shared: Arc<Shared>,
    pub(super) cfg: Arc<Config>,
}

pub(super) fn fixture(tag: &str, base_url: &str) -> Fixture {
    let tree = TempTree::new("oir-control", tag);
    let cfg_json = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": base_url, "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}}
    });
    std::fs::write(tree.cfg().join("config.json"), cfg_json.to_string()).unwrap();
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_owned(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_owned(), tree.home().display().to_string()),
    ]);
    let shared = Arc::new(Shared::default());
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    Fixture { tree, shared, cfg }
}

pub(super) async fn wait_idle(shared: &Shared, sid: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while shared.sessions.is_running(sid) {
        assert!(Instant::now() < deadline, "session {sid} did not finish");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

pub(super) fn read_body(stream: &mut TcpStream) -> String {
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
pub(super) fn mock_sse(text: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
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
                "id": "t", "model": "m/one",
                "choices": [{"delta": {"role": "assistant", "content": text.as_str()}, "finish_reason": null}],
                "usage": null
            });
            let c2 = serde_json::json!({
                "id": "t", "model": "m/one",
                "choices": [{"delta": {}, "finish_reason": "stop"}], "usage": null
            });
            let c3 = serde_json::json!({
                "id": "t", "model": "m/one", "choices": [],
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

pub(super) fn event_kinds(shared: &Shared, cfg: &Config, sid: &str) -> Vec<String> {
    shared
        .store(cfg)
        .unwrap()
        .head_path(sid)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

#[test]
fn idle_plain_session_queue_steer_rejected_without_detached_turn() {
    let (port, bodies) = mock_sse("plain answer");
    let f = fixture("plain", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    drop(store);
    for request in [
        Request::Queue {
            session_id: sid.clone(),
            text: "plain queued".to_owned(),
        },
        Request::Steer {
            session_id: sid.clone(),
            text: "plain steered".to_owned(),
        },
    ] {
        let line = handle_control(&request, &f.cfg, &f.shared);
        let Line::Error { message, .. } = line else {
            panic!("idle plain control must be refused: {line:?}");
        };
        assert!(
            message.contains(&format!("-s {sid}")),
            "refusal points at -s resume: {message}"
        );
        assert!(!f.shared.sessions.is_running(&sid), "no detached lease");
        let lease = f
            .shared
            .sessions
            .begin_run(&sid)
            .expect("slot-free begin_run");
        assert!(
            f.shared.sessions.next_or_finish(&sid, lease.id).is_none(),
            "rejected text must not sit in the slot queue"
        );
    }
    assert!(
        bodies.lock().expect("bodies").is_empty(),
        "no model request for refused idle turns"
    );
    drop(f.tree);
}

#[test]
fn idle_child_session_steer_queue_rejected_without_detached_turn() {
    let (port, bodies) = mock_sse("plain answer");
    let f = fixture("child-reject", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).expect("store");
    let parent = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .expect("parent");
    let child = store
        .create_session(
            &f.tree.work().to_string_lossy(),
            SessionOptions {
                parent_session: parent.clone(),
                ..SessionOptions::default()
            },
        )
        .expect("child");
    let peer_child = store
        .create_session(
            &f.tree.work().to_string_lossy(),
            SessionOptions {
                parent_session: parent.clone(),
                agent: "peer:agy".to_owned(),
                ..SessionOptions::default()
            },
        )
        .expect("peer child");
    drop(store);
    for request in [
        Request::Steer {
            session_id: child.clone(),
            text: "hi".to_owned(),
        },
        Request::Queue {
            session_id: child.clone(),
            text: "hi".to_owned(),
        },
    ] {
        let line = handle_control(&request, &f.cfg, &f.shared);
        let Line::Error { message, .. } = line else {
            panic!("idle child control must be refused: {line:?}");
        };
        assert!(message.contains("agent_prompt"), "{message}");
        assert!(message.contains(&child), "{message}");
        assert!(!f.shared.sessions.is_running(&child), "no detached lease");
        // Nothing was queued into a slot either.
        let lease = f
            .shared
            .sessions
            .begin_run(&child)
            .expect("slot-free begin_run");
        assert!(
            f.shared.sessions.next_or_finish(&child, lease.id).is_none(),
            "rejected text must not sit in the slot queue"
        );
    }
    let line = handle_control(
        &Request::Queue {
            session_id: peer_child.clone(),
            text: "hi".to_owned(),
        },
        &f.cfg,
        &f.shared,
    );
    let Line::Error { message, .. } = line else {
        panic!("idle peer child queue must be refused: {line:?}");
    };
    assert!(message.contains("peer_prompt"), "{message}");
    assert!(
        bodies.lock().expect("bodies").is_empty(),
        "no model request for refused child turns"
    );
}
