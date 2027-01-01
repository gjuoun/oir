//! B1 regression: disconnect kills the session's jobs in json mode and
//! in text mode during a first-step foreground tool (no TextDelta/emit).
use super::tests::{fixture, serve_replies, sse_text, sse_tool};
use crate::client::daemon::proto::RunOverrides;
use crate::client::daemon::test_support::{assert_bash_killed, drive_until_bash, run_req};
use crate::kernel::jobs::WakeCheck;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;
struct Setup {
    f: super::tests::Fixture,
    cfg: Arc<crate::kernel::config::Config>,
    req: crate::client::daemon::proto::Request,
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
    let bodies = serve_replies(listener, false, move |n, _| reply(n));
    let (cfg, req) = run_req(&f.tree, &f.shared, overrides);
    Setup {
        f,
        cfg,
        req,
        bodies,
    }
}
fn assert_killed_and_stopped(s: &Setup, sid: &str, pidfile: &std::path::Path) {
    assert_bash_killed(&s.f.shared, sid, pidfile);
    let before = s.bodies.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(250));
    let __a = s.bodies.lock().unwrap().len();
    assert_eq!(__a, before, "no detached wake turn after disconnect");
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
    let log = s.f.tree.cfg().join("conn.log");
    let __a0 = s.f.shared.clone();
    let __a1 = s.cfg.clone();
    let sid = drive_until_bash(__a0, __a1, s.req.clone(), log, pidfile.clone(), None).await;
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
    let log = s.f.tree.cfg().join("conn.log");
    let __a0 = s.f.shared.clone();
    let __a1 = s.cfg.clone();
    let sid = drive_until_bash(__a0, __a1, s.req.clone(), log, pidfile.clone(), None).await;
    assert_killed_and_stopped(&s, &sid, &pidfile);
    assert_eq!(s.bodies.lock().unwrap().len(), 1, "no second model turn");
    drop(s.f.tree);
}
