//! Control-request detached wakes: idle queue/steer on a host session
//! must route back into the host loop, while a plain session still runs
//! a normal oir turn.

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::client::daemon::host_run::ensure_host_session;
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::{CliOverrides, Config};
use crate::kernel::store::SessionOptions;
use crate::kernel::types::kind;

struct Fixture {
    tree: TempTree,
    shared: Arc<Shared>,
    cfg: Arc<Config>,
    record: PathBuf,
}

fn fixture(tag: &str, base_url: &str) -> Fixture {
    let tree = TempTree::new("oir-control-host", tag);
    let record = tree.cfg().join("record.jsonl");
    let peers = tree.cfg().join("peers");
    std::fs::create_dir_all(&peers).unwrap();
    let fake = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/src/kernel/peer/tests/fake_acp.mjs"
    );
    let tpl = format!(
        "---\ntype: acp\ncommand: [\"bun\", \"run\", \"{fake}\"]\nenv: {{FAKE_ACP_RECORD: \"{}\", FAKE_ACP_MODE: \"set_model\", FAKE_ACP_DELAY_MS: \"0\"}}\ndescription: fake host harness\n---\n",
        record.display()
    );
    std::fs::write(peers.join("fake.md"), tpl).unwrap();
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
    shared.set_http_mcp_addr("127.0.0.1:9".parse().unwrap());
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    Fixture {
        tree,
        shared,
        cfg,
        record,
    }
}

fn frames(record: &Path) -> Vec<Value> {
    std::fs::read_to_string(record)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn prompt_texts(frame: &Value) -> Vec<String> {
    frame["params"]["prompt"]
        .as_array()
        .map_or_default(|items| {
            items
                .iter()
                .filter_map(|p| p["text"].as_str().map(str::to_owned))
                .collect()
        })
}

async fn wait_idle(shared: &Shared, sid: &str) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while shared.sessions.is_running(sid) {
        assert!(Instant::now() < deadline, "session {sid} did not finish");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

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

fn event_kinds(shared: &Shared, cfg: &Config, sid: &str) -> Vec<String> {
    shared
        .store(cfg)
        .unwrap()
        .head_path(sid)
        .unwrap()
        .into_iter()
        .map(|e| e.kind)
        .collect()
}

async fn wake_host(tag: &str, steer: bool, text: &str) {
    let f = fixture(tag, "http://127.0.0.1:9/v1");
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = ensure_host_session(&mut store, &f.cfg, Some("fake")).unwrap();
    drop(store);
    let request = if steer {
        Request::Steer {
            session_id: sid.clone(),
            text: text.to_owned(),
        }
    } else {
        Request::Queue {
            session_id: sid.clone(),
            text: text.to_owned(),
        }
    };
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let line = handle_control(&request, &f.cfg, &f.shared);
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            wait_idle(&f.shared, &sid).await;
        })
        .await;
    let prompts: Vec<Vec<String>> = frames(&f.record)
        .iter()
        .filter(|frame| frame["method"] == "session/prompt")
        .map(prompt_texts)
        .collect();
    assert_eq!(prompts.len(), 1, "{prompts:?}");
    assert!(
        prompts[0][0].ends_with(&format!("\n\n{text}")),
        "{}",
        prompts[0][0]
    );
    let kinds = event_kinds(&f.shared, &f.cfg, &sid);
    for expected in [kind::HOST_SESSION, kind::USER, kind::ASSISTANT] {
        assert!(
            kinds.iter().any(|k| k == expected),
            "missing {expected}: {kinds:?}"
        );
    }
    drop(f.tree);
}

#[tokio::test]
async fn idle_host_session_queue_wake_runs_host_loop() {
    wake_host("queue", false, "queued text").await;
}

#[tokio::test]
async fn idle_host_session_steer_wake_runs_host_loop() {
    wake_host("steer", true, "steered text").await;
}

#[tokio::test]
async fn idle_plain_session_queue_wake_runs_normal_turn() {
    let (port, bodies) = mock_sse("plain answer");
    let f = fixture("plain", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    drop(store);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let line = handle_control(
                &Request::Queue {
                    session_id: sid.clone(),
                    text: "plain queued".to_owned(),
                },
                &f.cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            wait_idle(&f.shared, &sid).await;
        })
        .await;
    {
        let bodies = bodies.lock().unwrap();
        assert_eq!(bodies.len(), 1);
        assert!(bodies[0].contains("plain queued"), "{}", bodies[0]);
    }
    let kinds = event_kinds(&f.shared, &f.cfg, &sid);
    assert!(!kinds.iter().any(|k| k == kind::HOST_SESSION), "{kinds:?}");
    assert!(kinds.iter().any(|k| k == kind::USER), "{kinds:?}");
    assert!(kinds.iter().any(|k| k == kind::ASSISTANT), "{kinds:?}");
    assert!(
        frames(&f.record).is_empty(),
        "plain session must not start the host harness"
    );
    drop(f.tree);
}
