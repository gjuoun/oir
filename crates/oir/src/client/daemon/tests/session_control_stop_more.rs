//! Fix1 S5: real foreground bash killed by session stop, and real
//! agent_executor child stop waking the parent once.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::super::tests::{fixture, read_body, wait_idle};
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::kernel::config::CliOverrides;
use crate::kernel::jobs::{JobKind, JobOutcome, JobState};
use crate::kernel::store::SessionOptions;

fn sse_text(text: &str) -> Vec<u8> {
    format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    )
    .into_bytes()
}

fn sse_tool(name: &str, input: &serde_json::Value) -> Vec<u8> {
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

fn serve(
    listener: TcpListener,
    reply: impl Fn(usize, &str) -> Vec<u8> + Send + Sync + 'static,
) -> Arc<Mutex<Vec<String>>> {
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let parent_n = Arc::new(AtomicUsize::new(0));
    let reply = Arc::new(reply);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let seen = seen.clone();
            let parent_n = parent_n.clone();
            let reply = reply.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let body = read_body(&mut stream);
                seen.lock().unwrap().push(body.clone());
                let n = if body.contains("<active_agent") {
                    1000
                } else {
                    parent_n.fetch_add(1, Ordering::SeqCst)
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

#[tokio::test]
async fn stop_kills_registered_foreground_bash() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let f = fixture("stop-fg", &format!("http://127.0.0.1:{port}/v1"));
    let bodies = serve(listener, |n, _| {
        if n == 0 {
            sse_tool(
                "bash",
                &serde_json::json!({"command": "echo $$ > fg.pid; printf started; sleep 30"}),
            )
        } else {
            sse_text("after")
        }
    });
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    drop(store);
    let pidfile = f.tree.work().join("fg.pid");
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let line = handle_control(
                &Request::Queue {
                    session_id: sid.clone(),
                    text: "run".to_owned(),
                },
                &f.cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if crate::kernel::jobs::list_for_owner(&sid)
                    .iter()
                    .any(|r| r.kind == JobKind::Bash && r.state == JobState::Running)
                    && std::fs::read_to_string(&pidfile)
                        .is_ok_and(|s| s.trim().parse::<u32>().is_ok())
                {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "foreground bash never registered"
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
    let row = crate::kernel::jobs::list_for_owner(&sid)
        .into_iter()
        .find(|r| r.kind == JobKind::Bash)
        .expect("bash row");
    assert_eq!(row.state, JobState::Cancelled);
    assert_eq!(
        crate::kernel::jobs::get(&row.id).unwrap().outcome,
        Some(JobOutcome::Killed)
    );
    #[cfg(unix)]
    {
        let pid = std::fs::read_to_string(&pidfile)
            .expect("pid")
            .trim()
            .to_owned();
        let alive = std::process::Command::new("kill")
            .args(["-0", "--", &format!("-{pid}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|st| st.success());
        assert!(!alive, "foreground process group {pid} survived stop");
    }
    assert_eq!(
        bodies.lock().unwrap().len(),
        1,
        "turn cancelled, no next turn"
    );
    drop(f.tree);
}

#[tokio::test]
async fn stop_child_session_real_executor_wakes_parent_once() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let f = fixture("stop-real-child", &format!("http://127.0.0.1:{port}/v1"));
    let agents = f.tree.work().join(".oir/agents");
    std::fs::create_dir_all(&agents).unwrap();
    std::fs::write(
        agents.join("worker.md"),
        "---\ndescription: test worker\n---\nYou are worker.",
    )
    .unwrap();
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_owned(),
            f.tree.cfg().display().to_string(),
        ),
        ("HOME".to_owned(), f.tree.home().display().to_string()),
    ]);
    let cfg = f
        .shared
        .config(f.tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    assert!(!cfg.subagent_templates.is_empty(), "worker template loaded");
    let bodies = serve(listener, |n, _| match n {
        0 => sse_tool(
            "agent_prompt",
            &serde_json::json!({"preset": "worker", "task": "slow work"}),
        ),
        1 => sse_text("waiting"),
        1000 => {
            std::thread::sleep(Duration::from_secs(5));
            sse_text("CHILD DONE")
        }
        _ => sse_text("PARENT DONE"),
    });
    let mut store = f.shared.store(&cfg).unwrap();
    let parent = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    drop(store);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let line = handle_control(
                &Request::Queue {
                    session_id: parent.clone(),
                    text: "run".to_owned(),
                },
                &cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            let deadline = Instant::now() + Duration::from_secs(10);
            let child = loop {
                if let Some(row) = crate::kernel::jobs::list_for_owner(&parent)
                    .into_iter()
                    .find(|r| r.kind == JobKind::Agent && r.state == JobState::Running)
                {
                    break row.id;
                }
                assert!(Instant::now() < deadline, "agent child job never started");
                tokio::time::sleep(Duration::from_millis(15)).await;
            };
            let line = handle_control(
                &Request::Stop {
                    session_id: child.clone(),
                },
                &cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            assert!(f.shared.sessions.is_stopped(&child));
            wait_idle(&f.shared, &parent).await;
            crate::kernel::jobs::remove(&child);
        })
        .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let seen = bodies.lock().unwrap().clone();
    let parent_bodies: Vec<&String> = seen
        .iter()
        .filter(|b| !b.contains("<active_agent"))
        .collect();
    assert_eq!(
        parent_bodies.len(),
        3,
        "tool + waiting + one wake: {} (all {})",
        parent_bodies.len(),
        seen.len()
    );
    let wake = parent_bodies[2];
    assert!(
        wake.contains("agent-result") && wake.contains("killed"),
        "wake injects cancelled report: {wake}"
    );
    assert!(!f.shared.sessions.is_stopped(&parent));
    drop(f.tree);
}
