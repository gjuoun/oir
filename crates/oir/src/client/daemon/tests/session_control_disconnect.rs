//! Run-connection disconnect (OIR-180 Step 9): abort kills the session's
//! jobs, marks it stopped, and starts no detached wake turn.

use std::collections::BTreeMap;
use std::io::Write;
use std::net::TcpListener;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::super::tests::{fixture, read_body};
use crate::client::daemon::connection::handle_connection;
use crate::client::daemon::proto::{self, Request, RunOverrides, RunPrompt};
use crate::kernel::config::CliOverrides;
use crate::kernel::jobs::{JobState, WakeCheck};

fn sse_text(text: &str) -> Vec<u8> {
    format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"content":text},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{},"finish_reason":"stop"}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[],"usage":{"prompt_tokens":3,"completion_tokens":2}}),
    )
    .into_bytes()
}

fn sse_bash(command: &str) -> Vec<u8> {
    let args = serde_json::to_string(&serde_json::json!({"command": command, "background": true}))
        .unwrap();
    let (h, t) = args.split_at(args.len() / 2);
    format!(
        "data: {}\n\ndata: {}\n\ndata: {}\n\ndata: {}\n\ndata: [DONE]\n\n",
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_b","type":"function","function":{"name":"bash","arguments":h}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":t}}]},"finish_reason":null}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[{"delta":{},"finish_reason":"tool_calls"}],"usage":null}),
        serde_json::json!({"id":"t","model":"m/one","choices":[],"usage":{"prompt_tokens":11,"completion_tokens":7}}),
    )
    .into_bytes()
}

#[tokio::test]
async fn run_disconnect_kills_bash_job_and_starts_no_wake() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let f = fixture("disconnect", &format!("http://127.0.0.1:{port}/v1"));
    let pidfile = f.tree.work().join("pid");
    let command = format!("echo $$ > {}; sleep 30", pidfile.display());
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let counter = Arc::new(AtomicUsize::new(0));
    let seen = bodies.clone();
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let seen = seen.clone();
            let counter = counter.clone();
            let command = command.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                let body = read_body(&mut stream);
                seen.lock().unwrap().push(body);
                let n = counter.fetch_add(1, Ordering::SeqCst);
                let out = if n == 0 {
                    sse_bash(&command)
                } else {
                    sse_text("waiting")
                };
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
    let req = Request::Run {
        version: proto::VERSION.to_owned(),
        cwd: f.tree.work().to_string_lossy().into_owned(),
        overrides: RunOverrides::default(),
        prompt: RunPrompt {
            prefix: String::new(),
            base: "run".to_owned(),
            image_count: 0,
        },
        env,
    };
    let encoded = proto::encode_request(&req).unwrap();
    let shared = f.shared.clone();
    let log = f.tree.cfg().join("disconnect.log");
    let pidfile_wait = pidfile.clone();
    let bodies_wait = bodies.clone();
    let work = f.tree.work().to_path_buf();
    let local = tokio::task::LocalSet::new();
    let sid = local
        .run_until(async move {
            tokio::task::spawn_local(crate::client::daemon::session_run::wake_watchdog(
                shared.clone(),
            ));
            let (mut client, server_stream) = tokio::net::UnixStream::pair().unwrap();
            let shutdown = std::rc::Rc::new(tokio::sync::Notify::new());
            let server = tokio::task::spawn_local(handle_connection(
                server_stream,
                shutdown,
                log,
                shared.clone(),
            ));
            tokio::io::AsyncWriteExt::write_all(&mut client, encoded.as_bytes())
                .await
                .unwrap();
            tokio::io::AsyncWriteExt::write_all(&mut client, b"\n")
                .await
                .unwrap();
            tokio::io::AsyncWriteExt::flush(&mut client).await.unwrap();
            let store = shared.store(&cfg).unwrap();
            let deadline = Instant::now() + Duration::from_secs(10);
            let sid = loop {
                if let Some(info) = store.list_sessions(10).unwrap().into_iter().next()
                    && crate::kernel::jobs::list_for_owner(&info.id)
                        .iter()
                        .any(|r| r.kind == crate::kernel::jobs::JobKind::Bash)
                    && std::fs::read_to_string(&pidfile_wait)
                        .is_ok_and(|s| s.trim().parse::<u32>().is_ok())
                {
                    break info.id;
                }
                assert!(Instant::now() < deadline, "bash job never started");
                tokio::time::sleep(Duration::from_millis(15)).await;
            };
            let body_deadline = Instant::now() + Duration::from_secs(10);
            while bodies_wait.lock().unwrap().len() < 2 {
                assert!(
                    Instant::now() < body_deadline,
                    "second turn never requested"
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            drop(client);
            let _ = server.await;
            sid
        })
        .await;
    let shared = f.shared.clone();
    assert!(shared.sessions.is_stopped(&sid), "session marked stopped");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let rows = crate::kernel::jobs::list_for_owner(&sid);
        if let Some(row) = rows
            .iter()
            .find(|r| r.kind == crate::kernel::jobs::JobKind::Bash)
            && row.state == JobState::Cancelled
        {
            let d = crate::kernel::jobs::get(&row.id).unwrap();
            assert_eq!(d.outcome, Some(crate::kernel::jobs::JobOutcome::Killed));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "bash job not killed on disconnect"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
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
            .is_ok_and(|s| s.success());
        assert!(!alive, "bash process group {pid} survived disconnect");
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    let seen = bodies.lock().unwrap().clone();
    assert_eq!(seen.len(), 2, "no detached wake turn: {}", seen.len());
    assert_eq!(
        crate::kernel::jobs::wake_state(&sid),
        WakeCheck::Quiescent,
        "silent disconnect kill leaves no pending wake"
    );
    let _ = work;
    drop(f.tree);
}
