//! Control-request detached wakes: an idle queue/steer on a plain
//! session starts a normal oir turn on a detached task.
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::{TempTree, env_for};
use crate::kernel::config::{CliOverrides, Config};
use crate::kernel::store::SessionOptions;
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
pub(super) struct Fixture {
    pub(super) tree: TempTree,
    pub(super) shared: Arc<Shared>,
    pub(super) cfg: Arc<Config>,
}
pub(super) fn sse_text(text: &str) -> Vec<u8> {
    format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    )
    .into_bytes()
}
pub(super) fn sse_tool(name: &str, input: &serde_json::Value) -> Vec<u8> {
    let args = serde_json::to_string(input).unwrap();
    let (h, t) = args.split_at(args.len() / 2);
    format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_b","type":"function","function":{"name":name,"arguments":h}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":t}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    )
    .into_bytes()
}
pub(super) fn serve_replies(
    listener: TcpListener,
    route_child: bool,
    reply: impl Fn(usize, &str) -> Vec<u8> + Send + Sync + 'static,
) -> Arc<Mutex<Vec<String>>> {
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let counter = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let reply = Arc::new(reply);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let seen = seen.clone();
            let counter = counter.clone();
            let reply = reply.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let body = read_body(&mut stream);
                seen.lock().unwrap().push(body.clone());
                let n = if route_child && body.contains("<active_agent") {
                    1000
                } else {
                    counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst)
                };
                let out = reply(n, &body);
                let head = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                    out.len()
                );
                let _ = stream.write_all(head.as_bytes());
                let _ = stream.write_all(&out);
                let _ = stream.flush();
            });
        }
    });
    bodies
}
pub(super) fn fixture(tag: &str, base_url: &str) -> Fixture {
    let config = serde_json::json!({"model": "m/one", "providers": {"p": {"api":
    "openai-compatible", "base_url": base_url, "api_key": "k"}}, "models": {"m/one": {"provider":
    "p"}}})
    .to_string();
    let (tree, work, env) =
        crate::client::daemon::test_support::fixture_with_config("oir-control", tag, &config);
    let shared = Arc::new(Shared::default());
    let cfg = shared
        .config(&work, &CliOverrides::default(), &env)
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
    let out = sse_text(text);
    let bodies = serve_replies(listener, false, move |_, _| out.clone());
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
pub(super) fn env_for_fixture(f: &Fixture) -> BTreeMap<String, String> {
    env_for(&f.tree)
}
pub(super) fn new_session(f: &Fixture) -> String {
    let mut store = f.shared.store(&f.cfg).expect("store");
    let sid = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .expect("session");
    drop(store);
    sid
}
pub(super) fn new_child(f: &Fixture, parent: &str, agent: Option<&str>) -> String {
    let mut store = f.shared.store(&f.cfg).expect("store");
    let child = store
        .create_session(
            &f.tree.work().to_string_lossy(),
            SessionOptions {
                parent_session: parent.to_owned(),
                agent: agent.map_or_default(str::to_owned),
                ..SessionOptions::default()
            },
        )
        .expect("child session");
    drop(store);
    child
}
pub(super) fn ctrl(f: &Fixture, request: &Request) -> Line {
    handle_control(request, &f.cfg, &f.shared)
}
pub(super) fn stop_req(sid: &str) -> Request {
    Request::Stop {
        session_id: sid.to_owned(),
    }
}
pub(super) fn show_state(f: &Fixture, sid: &str) -> String {
    let Line::Session { session } = ctrl(
        f,
        &Request::Show {
            session_id: sid.to_owned(),
        },
    ) else {
        panic!("show must return session for {sid}")
    };
    session.state
}
/// Assert a control request is refused with an error naming every needle,
/// starts no detached lease, and (when `slot_free`) queued nothing.
pub(super) fn assert_refused(
    f: &Fixture,
    sid: &str,
    request: &Request,
    needles: &[&str],
    slot_free: bool,
) {
    let line = ctrl(f, request);
    let Line::Error { message, .. } = line else {
        panic!("control on {sid} must be refused: {line:?}");
    };
    for needle in needles {
        let __a = message.contains(needle);
        assert!(__a, "{sid} refusal {needle:?}: {message}");
    }
    if slot_free {
        let __a = !f.shared.sessions.is_running(sid);
        assert!(__a, "no detached lease for {sid}");
        let __c1 = f.shared.sessions.begin_run(sid);
        let lease = __c1.expect("slot-free begin_run");
        assert!(
            f.shared.sessions.next_or_finish(sid, lease.id).is_none(),
            "rejected text must not sit in the slot queue for {sid}"
        );
    }
}
#[test]
fn idle_plain_session_queue_steer_rejected_without_detached_turn() {
    let (port, bodies) = mock_sse("plain answer");
    let f = fixture("plain", &format!("http://127.0.0.1:{port}/v1"));
    let sid = new_session(&f);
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
        assert_refused(&f, &sid, &request, &[&format!("-s {sid}")], true);
    }
    let __a = bodies.lock().expect("bodies").is_empty();
    assert!(__a, "no model request for refused idle turns");
    drop(f.tree);
}
#[test]
fn idle_child_session_steer_queue_rejected_without_detached_turn() {
    let (port, bodies) = mock_sse("plain answer");
    let f = fixture("child-reject", &format!("http://127.0.0.1:{port}/v1"));
    let parent = new_session(&f);
    let child = new_child(&f, &parent, None);
    let peer_child = new_child(&f, &parent, Some("peer:agy"));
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
        assert_refused(&f, &child, &request, &["agent_prompt", &child], true);
    }
    assert_refused(
        &f,
        &peer_child,
        &Request::Queue {
            session_id: peer_child.clone(),
            text: "hi".to_owned(),
        },
        &["peer_prompt"],
        false,
    );
    let __a = bodies.lock().expect("bodies").is_empty();
    assert!(__a, "no model request for refused child turns");
}
