//! Root runner wake tests (OIR-179 Step 6, split from
//! session_control tests for the 300-line gate).

use std::collections::BTreeMap;
use std::io::Write;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::tests::{event_kinds, fixture, read_body, wait_idle};
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::{CliOverrides, Config};
use crate::kernel::store::SessionOptions;

fn sse_chunks(chunks: &[serde_json::Value]) -> String {
    let mut out = String::new();
    for c in chunks {
        out.push_str(&format!("data: {c}\n\n"));
    }
    out.push_str("data: [DONE]\n\n");
    out
}
fn text_reply(text: &str) -> String {
    sse_chunks(&[
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"role":"assistant","content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    ])
}
fn bash_tool_reply(command: &str) -> String {
    let args = serde_json::to_string(&serde_json::json!({"command": command, "background": true}))
        .unwrap();
    let (h, t) = args.split_at(args.len() / 2);
    sse_chunks(&[
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_b","type":"function","function":{"name":"bash","arguments":h}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":t}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    ])
}
/// Scripted mock: request 0 -> bash tool call, request 1 -> text, later -> final text.
fn mock_scripted(command: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::clone(&bodies);
    let command = command.to_owned();
    std::thread::spawn(move || {
        for (n, mut stream) in listener.incoming().flatten().enumerate() {
            let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
            let body = read_body(&mut stream);
            seen.lock().expect("bodies").push(body);
            let out = match n {
                0 => bash_tool_reply(&command),
                1 => text_reply("waiting"),
                _ => text_reply("final answer"),
            };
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
async fn detached_runner_wakes_on_bash_completion_and_goes_idle() {
    let (port, bodies) = mock_scripted("sleep 0.3; printf done");
    let f = fixture("runner-wake", &format!("http://127.0.0.1:{port}/v1"));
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
                    text: "run bg".to_owned(),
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
        assert_eq!(
            bodies.len(),
            3,
            "tool + waiting + wake-turn requests: {}",
            bodies.len()
        );
        assert!(
            bodies[2].contains("bash-result"),
            "wake request injects bash-result: {}",
            bodies[2]
        );
    }
    let kinds = event_kinds(&f.shared, &f.cfg, &sid);
    assert_eq!(
        kinds.iter().filter(|k| *k == "assistant").count(),
        3,
        "tool + waiting + wake assistants: {kinds:?}"
    );
    assert!(kinds.iter().any(|k| k == "context"), "{kinds:?}");
    drop(f.tree);
}

#[tokio::test]
async fn detached_runner_stop_during_live_job_wait_suppresses_wake() {
    let (port, bodies) = mock_scripted("sleep 2; printf done");
    let f = fixture("runner-stop", &format!("http://127.0.0.1:{port}/v1"));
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
                    text: "run bg".to_owned(),
                },
                &f.cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            let deadline = Instant::now() + Duration::from_secs(10);
            while bodies.lock().unwrap().len() < 2 {
                assert!(
                    Instant::now() < deadline,
                    "turn1 never reached waiting text"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let line = handle_control(
                &Request::Stop {
                    session_id: sid.clone(),
                },
                &f.cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            wait_idle(&f.shared, &sid).await;
        })
        .await;
    assert!(f.shared.sessions.is_stopped(&sid));
    // Let the bash job finish; no wake turn may start after stop.
    let deadline = Instant::now() + Duration::from_secs(10);
    while crate::kernel::jobs::wake_state(&sid) != crate::kernel::jobs::WakeCheck::PendingWake {
        assert!(Instant::now() < deadline, "bash completion never noted");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(bodies.lock().unwrap().len(), 2, "no wake turn after stop");
    for row in crate::kernel::jobs::list_for_owner(&sid) {
        crate::kernel::jobs::remove(&row.id);
    }
    drop(f.tree);
}

fn fixture_two_models(tag: &str, base_url: &str) -> (TempTree, Arc<Shared>, Arc<Config>) {
    let tree = TempTree::new("oir-control", tag);
    let cfg_json = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": base_url, "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}, "m/two": {"provider": "p"}}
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
    (tree, shared, cfg)
}

#[tokio::test]
async fn detached_wake_uses_row_model_and_cwd_over_cfg() {
    let (port, bodies) = mock_scripted("pwd");
    let (tree, shared, cfg) =
        fixture_two_models("runner-row", &format!("http://127.0.0.1:{port}/v1"));
    let sub = tree.work().join("sub-row");
    std::fs::create_dir_all(&sub).unwrap();
    let sub_s = sub.to_string_lossy().into_owned();
    let mut store = shared.store(&cfg).unwrap();
    let sid = store
        .create_session(
            &sub_s,
            SessionOptions {
                model: "m/two".to_owned(),
                effort: "high".to_owned(),
                ..SessionOptions::default()
            },
        )
        .unwrap();
    drop(store);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let line = handle_control(
                &Request::Queue {
                    session_id: sid.clone(),
                    text: "run bg".to_owned(),
                },
                &cfg,
                &shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            wait_idle(&shared, &sid).await;
        })
        .await;
    {
        let bodies = bodies.lock().unwrap();
        assert_eq!(bodies.len(), 3, "tool + waiting + wake: {}", bodies.len());
        assert!(
            bodies[0].contains("m/two"),
            "row model wins over cfg m/one: {}",
            &bodies[0][..600.min(bodies[0].len())]
        );
        assert!(
            bodies[0].contains("\"reasoning_effort\":\"high\""),
            "row effort high reaches the wire: {}",
            &bodies[0][..600.min(bodies[0].len())]
        );
        assert!(bodies[2].contains("bash-result"), "wake injects pwd result");
        assert!(
            bodies[2].contains(&sub_s),
            "bash pwd ran in row cwd {sub_s}: {}",
            &bodies[2][bodies[2].len().saturating_sub(800)..]
        );
    }
    drop(tree);
}

#[path = "session_control_stop_child.rs"]
mod stop_child;
#[path = "session_control_stop_more.rs"]
mod stop_more;
