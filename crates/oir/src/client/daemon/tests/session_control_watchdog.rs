//! Watchdog wake tests (OIR-179 Step 10, split for the 300-line gate).

use std::time::{Duration, Instant};

use super::tests::{event_kinds, fixture, mock_sse};
use crate::kernel::store::SessionOptions;

fn settle_wake_agent(sid: &str, job: &str) {
    use crate::kernel::jobs::{CompletedAgent, JobKind, JobOutcome, JobSpec, JobState};
    crate::kernel::jobs::remove(job);
    // S1: a stopped owner rejects new registrations; settle the missing-row
    // report path instead to still exercise the watchdog stopped gate.
    let registered = !crate::kernel::jobs::owner_stopped(sid);
    if registered {
        assert!(crate::kernel::jobs::register(JobSpec {
            id: job.to_owned(),
            kind: JobKind::Agent,
            state: JobState::Running,
            name: String::new(),
            notify: true,
            owner_sid: sid.to_owned(),
            timeout_ms: None
        }));
    }
    let settled = crate::kernel::jobs::settle_agent(
        job,
        JobState::Done,
        JobOutcome::Ok,
        "t".to_owned(),
        CompletedAgent {
            parent_sid: sid.to_owned(),
            job_id: job.to_owned(),
            template_name: "worker".to_owned(),
            template_description: "w".to_owned(),
            status: "stop".to_owned(),
            name: String::new(),
            outcome: JobOutcome::Ok,
            content: "WAKE REPORT".to_owned(),
            report_path: String::new(),
            usage: crate::kernel::llm::Usage::default(),
            wake: true,
        },
    );
    assert_eq!(settled, registered);
}

#[tokio::test]
async fn watchdog_wakes_orphaned_root_but_not_stopped() {
    let (port, bodies) = mock_sse("wake answer");
    let f = fixture("watchdog", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).unwrap();
    let sid = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    let sid2 = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .unwrap();
    drop(store);
    settle_wake_agent(&sid, "agent-wake-watchdog-1");
    let local = tokio::task::LocalSet::new();
    local
        .run_until(async {
            tokio::task::spawn_local(crate::client::daemon::session_run::wake_watchdog(
                f.shared.clone(),
            ));
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                if !f.shared.sessions.is_running(&sid) && !bodies.lock().unwrap().is_empty() {
                    break;
                }
                assert!(
                    Instant::now() < deadline,
                    "watchdog wake turn never finished: running={} stopped={} wake={:?} owners={:?} bodies={}",
                    f.shared.sessions.is_running(&sid),
                    f.shared.sessions.is_stopped(&sid),
                    crate::kernel::jobs::wake_state(&sid),
                    crate::kernel::jobs::pending_wake_owners(),
                    bodies.lock().unwrap().len()
                );
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            let lease2 = f.shared.sessions.begin_run(&sid2).unwrap();
            assert!(f.shared.sessions.stop(&sid2).is_ok());
            drop(lease2);
            settle_wake_agent(&sid2, "agent-wake-watchdog-2");
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(
                !f.shared.sessions.is_running(&sid2),
                "stopped session must not wake"
            );
        })
        .await;
    {
        let bodies = bodies.lock().unwrap();
        assert_eq!(
            bodies.len(),
            1,
            "only the orphan wake request: {}",
            bodies.len()
        );
        assert!(
            bodies[0].contains("agent-result") && bodies[0].contains("WAKE REPORT"),
            "wake turn injects report"
        );
    }
    let kinds = event_kinds(&f.shared, &f.cfg, &sid);
    assert!(kinds.iter().any(|k| k == "context"), "{kinds:?}");
    crate::kernel::jobs::remove("agent-wake-watchdog-1");
    crate::kernel::jobs::remove("agent-wake-watchdog-2");
    drop(f.tree);
}

#[path = "session_control_disconnect.rs"]
mod disconnect;
#[path = "session_control_disconnect_b1.rs"]
mod disconnect_b1;
#[path = "session_control_watchdog_retention.rs"]
mod retention;
