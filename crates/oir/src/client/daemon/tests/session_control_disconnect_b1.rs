//! B1 regression: disconnect kills the session's jobs in json mode and
//! in text mode during a first-step foreground tool (no TextDelta/emit).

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
use crate::kernel::jobs::{JobKind, JobOutcome, JobState, WakeCheck};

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
    reply: impl Fn(usize) -> Vec<u8> + Send + Sync + 'static,
) -> Arc<Mutex<Vec<String>>> {
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    let counter = Arc::new(AtomicUsize::new(0));
    let reply = Arc::new(reply);
    std::thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let seen = seen.clone();
            let counter = counter.clone();
            let reply = reply.clone();
            std::thread::spawn(move || {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
                seen.lock().unwrap().push(read_body(&mut stream));
                let out = reply(counter.fetch_add(1, Ordering::SeqCst));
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

struct Setup {
    f: super::super::tests::Fixture,
    cfg: Arc<crate::kernel::config::Config>,
    req: Request,
    bodies: Arc<Mutex<Vec<String>>>,
}

fn setup(
    tag: &str,
    overrides: RunOverrides,
    reply: impl Fn(usize) -> Vec<u8> + Send + Sync + 'static,
) -> Setup {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let f = fixture(tag, &format!("http://127.0.0.1:{port}/v1"));
    let bodies = serve(listener, reply);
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
        overrides,
        prompt: RunPrompt {
            prefix: String::new(),
            base: "run".to_owned(),
            image_count: 0,
        },
        env,
    };
    Setup {
        f,
        cfg,
        req,
        bodies,
    }
}

async fn drive_until_bash_and_disconnect(s: &Setup, pidfile: &std::path::Path) -> String {
    let encoded = proto::encode_request(&s.req).unwrap();
    let shared = s.f.shared.clone();
    let cfg = s.cfg.clone();
    let log = s.f.tree.cfg().join("conn.log");
    let pidfile = pidfile.to_path_buf();
    tokio::task::LocalSet::new()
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
                        .any(|r| r.kind == JobKind::Bash && r.state == JobState::Running)
                    && std::fs::read_to_string(&pidfile)
                        .is_ok_and(|s| s.trim().parse::<u32>().is_ok())
                {
                    break info.id;
                }
                assert!(Instant::now() < deadline, "bash job never started");
                tokio::time::sleep(Duration::from_millis(15)).await;
            };
            drop(client);
            let _ = server.await;
            sid
        })
        .await
}

fn assert_killed_and_stopped(s: &Setup, sid: &str, pidfile: &std::path::Path) {
    assert!(s.f.shared.sessions.is_stopped(sid), "session stopped");
    let row = crate::kernel::jobs::list_for_owner(sid)
        .into_iter()
        .find(|r| r.kind == JobKind::Bash)
        .expect("bash row");
    assert_eq!(row.state, JobState::Cancelled);
    let d = crate::kernel::jobs::get(&row.id).expect("detail");
    assert_eq!(d.outcome, Some(JobOutcome::Killed));
    #[cfg(unix)]
    {
        let pid = std::fs::read_to_string(pidfile)
            .expect("pid")
            .trim()
            .to_owned();
        let alive = std::process::Command::new("kill")
            .args(["-0", "--", &format!("-{pid}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|st| st.success());
        assert!(!alive, "process group {pid} survived disconnect");
    }
    let before = s.bodies.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(
        s.bodies.lock().unwrap().len(),
        before,
        "no detached wake turn after disconnect"
    );
    assert_eq!(crate::kernel::jobs::wake_state(sid), WakeCheck::Quiescent);
}

#[tokio::test]
async fn disconnect_json_mode_kills_bash_without_emitted_lines() {
    let s = setup(
        "disconnect-json",
        RunOverrides {
            output_format: Some("json".to_owned()),
            ..RunOverrides::default()
        },
        |n| {
            if n == 0 {
                sse_tool(
                    "bash",
                    &serde_json::json!({
                        "command": "echo $$ > json.pid; printf started; sleep 30",
                        "background": true
                    }),
                )
            } else {
                sse_text("waiting")
            }
        },
    );
    let pidfile = s.f.tree.work().join("json.pid");
    let sid = drive_until_bash_and_disconnect(&s, &pidfile).await;
    assert_killed_and_stopped(&s, &sid, &pidfile);
    drop(s.f.tree);
}

#[tokio::test]
async fn disconnect_text_first_step_foreground_bash_without_text_delta() {
    let s = setup("disconnect-text-fg", RunOverrides::default(), |n| {
        if n == 0 {
            sse_tool(
                "bash",
                &serde_json::json!({"command": "echo $$ > fg.pid; printf started; sleep 30"}),
            )
        } else {
            sse_text("unreachable")
        }
    });
    let pidfile = s.f.tree.work().join("fg.pid");
    let sid = drive_until_bash_and_disconnect(&s, &pidfile).await;
    assert_killed_and_stopped(&s, &sid, &pidfile);
    assert_eq!(s.bodies.lock().unwrap().len(), 1, "no second model turn");
    drop(s.f.tree);
}
