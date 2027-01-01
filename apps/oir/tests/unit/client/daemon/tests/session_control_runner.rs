//! Root runner wake tests (OIR-179 Step 6, split from
//! session_control tests for the 300-line gate).
use super::tests::{
    ctrl, event_kinds, fixture, new_session, serve_replies, sse_text, sse_tool, stop_req, wait_idle,
};
use crate::client::daemon::proto::Line;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::{wait_bodies, wait_until};
use crate::kernel::config::Config;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};
use std::time::Duration;
/// Scripted mock: request 0 -> bash tool call, request 1 -> text, later -> final text.
fn mock_scripted(command: &str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let command = command.to_owned();
    let bodies = serve_replies(listener, false, move |n, _| match n {
        0 => sse_tool(
            "bash",
            &serde_json::json!({"command": command.clone(), "background": true}),
        ),
        1 => sse_text("waiting"),
        _ => sse_text("final answer"),
    });
    (port, bodies)
}
/// Starts a live runner for a pre-created session the way a Run
/// connection would; queue/steer no longer start idle sessions.
pub(super) fn start_live_runner(cfg: &Arc<Config>, shared: &Arc<Shared>, sid: &str, text: &str) {
    let mut run_cfg = (**cfg).clone();
    run_cfg.session = Some(sid.to_owned());
    let prompt = crate::client::cli::PromptParts {
        prefix: String::new(),
        base: text.to_owned(),
    };
    let sid_slot = Arc::new(Mutex::new(None));
    let shared = Arc::clone(shared);
    let cfg = Arc::new(run_cfg);
    tokio::task::spawn_local(async move {
        let mut emit = |_line: Line| {};
        crate::client::daemon::session_run::run_session(
            &cfg, &shared, &prompt, &mut emit, &sid_slot,
        )
        .await;
    });
}
#[tokio::test]
async fn live_runner_wakes_on_bash_completion_and_goes_idle() {
    let (port, bodies) = mock_scripted("sleep 0.3; printf done");
    let f = fixture("runner-wake", &format!("http://127.0.0.1:{port}/v1"));
    let sid = new_session(&f);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            start_live_runner(&f.cfg, &f.shared, &sid, "run bg");
            wait_bodies(&bodies, 1, "runner never started").await;
            wait_idle(&f.shared, &sid).await;
        })
        .await;
    let bodies = bodies.lock().unwrap();
    let __h1 = bodies.len();
    assert_eq!(
        __h1,
        3,
        "tool + waiting + wake-turn requests: {}",
        bodies.len()
    );
    let __a = bodies[2].contains("bash-result");
    assert!(__a, "wake request injects bash-result: {}", bodies[2]);
    drop(bodies);
    let kinds = event_kinds(&f.shared, &f.cfg, &sid);
    let __a = kinds.iter().filter(|k| *k == "assistant").count();
    assert_eq!(__a, 3, "tool + waiting + wake assistants: {kinds:?}");
    assert!(kinds.iter().any(|k| k == "context"), "{kinds:?}");
    drop(f.tree);
}
#[tokio::test]
async fn live_runner_stop_during_live_job_wait_suppresses_wake() {
    let (port, bodies) = mock_scripted("sleep 2; printf done");
    let f = fixture("runner-stop", &format!("http://127.0.0.1:{port}/v1"));
    let sid = new_session(&f);
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            start_live_runner(&f.cfg, &f.shared, &sid, "run bg");
            wait_bodies(&bodies, 2, "turn1 never reached waiting text").await;
            let line = ctrl(&f, &stop_req(&sid));
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            wait_idle(&f.shared, &sid).await;
        })
        .await;
    assert!(f.shared.sessions.is_stopped(&sid));
    // Let the bash job finish; no wake turn may start after stop.
    wait_until(
        || crate::kernel::jobs::wake_state(&sid) == crate::kernel::jobs::WakeCheck::PendingWake,
        "bash completion never noted",
    )
    .await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(bodies.lock().unwrap().len(), 2, "no wake turn after stop");
    for row in crate::kernel::jobs::list_for_owner(&sid) {
        crate::kernel::jobs::remove(&row.id);
    }
    drop(f.tree);
}
#[path = "session_control_stop_child.rs"]
mod stop_child;
#[path = "session_control_stop_more.rs"]
mod stop_more;
