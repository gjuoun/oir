//! Fix1 S5: real foreground bash killed by session stop, and real
//! agent_executor child stop waking the parent once.
use super::super::tests::{
    ctrl, env_for_fixture, fixture, new_session, serve_replies, sse_text, sse_tool, stop_req,
    wait_idle,
};
use super::start_live_runner;
use crate::client::daemon::proto::Line;
use crate::client::daemon::test_support::{
    assert_bash_killed, load_ok, wait_until, write_template,
};
use crate::kernel::jobs::{JobKind, JobState};
use std::net::TcpListener;
use std::time::{Duration, Instant};
#[tokio::test]
async fn stop_kills_registered_foreground_bash() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let f = fixture("stop-fg", &format!("http://127.0.0.1:{port}/v1"));
    let bodies = serve_replies(listener, true, |n, _| {
        if n == 0 {
            sse_tool(
                "bash",
                &serde_json::json!({"command": "echo $$ > fg.pid; printf started; sleep 30"}),
            )
        } else {
            sse_text("after")
        }
    });
    let sid = new_session(&f);
    let pidfile = f.tree.work().join("fg.pid");
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            start_live_runner(&f.cfg, &f.shared, &sid, "run");
            let pidfile2 = pidfile.clone();
            let sid_c = sid.clone();
            wait_until(
                move || {
                    crate::kernel::jobs::list_for_owner(&sid_c)
                        .iter()
                        .any(|r| r.kind == JobKind::Bash && r.state == JobState::Running)
                        && std::fs::read_to_string(&pidfile2)
                            .is_ok_and(|s| s.trim().parse::<u32>().is_ok())
                },
                "foreground bash never registered",
            )
            .await;
            let line = ctrl(&f, &stop_req(&sid));
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            wait_idle(&f.shared, &sid).await;
        })
        .await;
    assert_bash_killed(&f.shared, &sid, &pidfile);
    let __a = bodies.lock().unwrap().len();
    assert_eq!(__a, 1, "turn cancelled, no next turn");
    drop(f.tree);
}
#[tokio::test]
async fn stop_child_session_real_executor_wakes_parent_once() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().unwrap().port();
    let f = fixture("stop-real-child", &format!("http://127.0.0.1:{port}/v1"));
    let __a0 = &f.tree.work().join(".oir/agents/worker.md");
    write_template(__a0, "---\ndescription: test worker\n---\nYou are worker.");
    let cfg = load_ok(&f.shared, f.tree.work(), &env_for_fixture(&f));
    assert!(!cfg.subagent_templates.is_empty(), "worker template loaded");
    let bodies = serve_replies(listener, true, |n, _| match n {
        0 => sse_tool(
            "agent_prompt",
            &serde_json::json!({"preset": "worker", "task": "slow work"}),
        ),
        1 => sse_text("waiting"),
        1000 => {
            let deadline = Instant::now() + Duration::from_secs(5);
            while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
                if remaining.is_zero() {
                    break;
                }
                std::thread::park_timeout(remaining);
            }
            sse_text("CHILD DONE")
        }
        _ => sse_text("PARENT DONE"),
    });
    let parent = new_session(&f);
    // new_session used f.cfg (pre-template); the runner must use the
    // reloaded cfg, which start_live_runner receives below via `cfg`.
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            start_live_runner(&cfg, &f.shared, &parent, "run");
            let mut child_job = String::new();
            wait_until(
                || {
                    if let Some(row) = crate::kernel::jobs::list_for_owner(&parent)
                        .into_iter()
                        .find(|r| r.kind == JobKind::Agent && r.state == JobState::Running)
                    {
                        child_job = row.id;
                        true
                    } else {
                        false
                    }
                },
                "agent child job never started",
            )
            .await;
            let line = crate::client::daemon::session_control::handle_control(
                &stop_req(&child_job),
                &cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            assert!(f.shared.sessions.is_stopped(&child_job));
            wait_idle(&f.shared, &parent).await;
            crate::kernel::jobs::remove(&child_job);
        })
        .await;
    let bodies8 = bodies.clone();
    wait_until(
        move || {
            let seen = bodies8.lock().unwrap();
            let parents: Vec<&String> = seen
                .iter()
                .filter(|b| !b.contains("<active_agent"))
                .collect();
            parents.len() == 3
                && parents[2].contains("agent-result")
                && parents[2].contains("killed")
        },
        "parent never received exactly one wake with cancelled agent-result",
    )
    .await;
    let seen = bodies.lock().unwrap().clone();
    let __g0 = seen.iter().filter(|b| !b.contains("<active_agent"));
    let parent_bodies: Vec<&String> = __g0.collect();
    assert_eq!(
        parent_bodies.len(),
        3,
        "tool + waiting + one wake: {} (all {})",
        parent_bodies.len(),
        seen.len()
    );
    let wake = parent_bodies[2];
    let __a = wake.contains("agent-result") && wake.contains("killed");
    assert!(__a, "wake injects cancelled report: {wake}");
    let agent_result_reports: usize = parent_bodies
        .iter()
        .map(|b| b.matches("</agent-result>").count())
        .sum();
    assert_eq!(
        agent_result_reports, 1,
        "exactly one agent-result report across parent bodies"
    );
    let killed_reports: usize = parent_bodies
        .iter()
        .map(|b| b.matches("outcome=\\\"killed\\\"").count())
        .sum();
    assert_eq!(
        killed_reports, 1,
        "exactly one killed agent-result report across parent bodies"
    );
    assert!(!f.shared.sessions.is_stopped(&parent));
    drop(f.tree);
}
