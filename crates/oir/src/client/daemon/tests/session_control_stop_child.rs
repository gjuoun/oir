//! Stop child session (OIR-180 Step 8): the parent runner receives exactly
//! one cancelled wake turn after stop <child sid>, since the parent itself
//! was not stopped.

use std::time::{Duration, Instant};

use super::super::tests::{fixture, mock_sse, wait_idle};
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::kernel::jobs::{
    CompletedAgent, JobKind, JobOutcome, JobSpec, JobState, notify_completion, register, remove,
    set_cancel, settle_agent, take_completed,
};
use crate::kernel::llm::Usage;
use crate::kernel::store::SessionOptions;

#[tokio::test]
async fn stop_child_session_wakes_parent_once_with_cancelled_report() {
    let (port, bodies) = mock_sse("PARENT REPLY");
    let f = fixture("stop-child", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).unwrap();
    let parent = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    let child = format!("stop-child-job-{}", std::process::id());
    store
        .create_session(
            &f.tree.work().to_string_lossy(),
            SessionOptions {
                id: Some(child.clone()),
                parent_session: parent.clone(),
                ..SessionOptions::default()
            },
        )
        .expect("child session");
    drop(store);
    remove(&child);
    let _ = take_completed(&parent);
    assert!(register(JobSpec {
        id: child.clone(),
        kind: JobKind::Agent,
        state: JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: parent.clone(),
        timeout_ms: None,
    }));
    set_cancel(&child, tokio_util::sync::CancellationToken::new());
    let child_lease = f.shared.sessions.begin_run(&child).expect("child lease");
    let child_token = child_lease.token.clone();
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            let line = handle_control(
                &Request::Queue {
                    session_id: parent.clone(),
                    text: "run".to_owned(),
                },
                &f.cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            let deadline = Instant::now() + Duration::from_secs(10);
            while bodies.lock().unwrap().is_empty() {
                assert!(Instant::now() < deadline, "parent turn never ran");
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(
                f.shared.sessions.is_running(&parent),
                "parent waits on live child job"
            );
            let line = handle_control(
                &Request::Stop {
                    session_id: child.clone(),
                },
                &f.cfg,
                &f.shared,
            );
            assert!(matches!(line, Line::Ack { .. }), "{line:?}");
            assert!(child_token.is_cancelled(), "child lease token cancelled");
            assert!(f.shared.sessions.is_stopped(&child));
            // Child executor settles its job cancelled; parent was not stopped
            // so this report must wake exactly one parent turn.
            assert!(settle_agent(
                &child,
                JobState::Cancelled,
                JobOutcome::Killed,
                "t".to_owned(),
                CompletedAgent {
                    parent_sid: parent.clone(),
                    job_id: child.clone(),
                    template_name: "worker".to_owned(),
                    template_description: "w".to_owned(),
                    status: "cancelled".to_owned(),
                    name: String::new(),
                    outcome: JobOutcome::Killed,
                    content: "CHILD CANCELLED".to_owned(),
                    report_path: String::new(),
                    usage: Usage::default(),
                    wake: true,
                }
            ));
            notify_completion();
            drop(child_lease);
            wait_idle(&f.shared, &parent).await;
        })
        .await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    let seen = bodies.lock().unwrap().clone();
    assert_eq!(
        seen.len(),
        2,
        "initial turn + one wake turn: {}",
        seen.len()
    );
    assert!(
        seen[1].contains("agent-result")
            && seen[1].contains("killed")
            && seen[1].contains("CHILD CANCELLED"),
        "wake injects cancelled report: {}",
        seen[1]
    );
    assert!(!f.shared.sessions.is_stopped(&parent), "parent not stopped");
    remove(&child);
    drop(f.tree);
}
