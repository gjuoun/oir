//! Running-child control tests (split from session_control tests
//! for the 300-line gate): steer enters the slot, queue is refused.

use super::tests::{fixture, mock_sse};
use crate::client::daemon::proto::{Line, Request};
use crate::client::daemon::session_control::handle_control;
use crate::kernel::store::SessionOptions;

#[test]
fn running_child_session_steer_enters_its_slot() {
    let (port, _bodies) = mock_sse("plain answer");
    let f = fixture("child-running", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).expect("store");
    let parent = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .expect("parent");
    let child = store
        .create_session(
            &f.tree.work().to_string_lossy(),
            SessionOptions {
                parent_session: parent.clone(),
                ..SessionOptions::default()
            },
        )
        .expect("child");
    drop(store);
    let _lease = f.shared.sessions.begin_run(&child).expect("lease");
    let line = handle_control(
        &Request::Steer {
            session_id: child.clone(),
            text: "focus".to_owned(),
        },
        &f.cfg,
        &f.shared,
    );
    assert!(matches!(line, Line::Ack { .. }), "{line:?}");
    assert_eq!(
        f.shared.sessions.take_steer(&child),
        vec!["focus".to_owned()]
    );
}

#[test]
fn running_child_session_queue_rejected_steer_still_ok() {
    let (port, _b) = mock_sse("x");
    let f = fixture("child-run-queue", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).expect("store");
    let parent = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .expect("parent");
    let child = store
        .create_session(
            &f.tree.work().to_string_lossy(),
            SessionOptions {
                parent_session: parent,
                ..SessionOptions::default()
            },
        )
        .expect("child");
    drop(store);
    let lease = f.shared.sessions.begin_run(&child).expect("lease");
    let line = handle_control(
        &Request::Queue {
            session_id: child.clone(),
            text: "later".to_owned(),
        },
        &f.cfg,
        &f.shared,
    );
    let Line::Error { message, .. } = line else {
        panic!("running child queue must be refused: {line:?}")
    };
    assert!(
        message.contains("queue") && message.contains("steer"),
        "{message}"
    );
    assert!(
        f.shared.sessions.next_or_finish(&child, lease.id).is_none(),
        "rejected queue text must not be enqueued"
    );
    let lease = f.shared.sessions.begin_run(&child).expect("re-lease");
    let line = handle_control(
        &Request::Steer {
            session_id: child.clone(),
            text: "focus".to_owned(),
        },
        &f.cfg,
        &f.shared,
    );
    assert!(matches!(line, Line::Ack { .. }), "{line:?}");
    assert_eq!(
        f.shared.sessions.take_steer(&child),
        vec!["focus".to_owned()]
    );
    drop(lease);
}

fn show_state(f: &super::tests::Fixture, sid: &str) -> String {
    let line = handle_control(
        &Request::Show {
            session_id: sid.to_owned(),
        },
        &f.cfg,
        &f.shared,
    );
    let Line::Session { session } = line else {
        panic!("show must return session: {line:?}")
    };
    session.state
}

#[test]
fn show_state_running_with_live_notify_job_only() {
    let (port, _b) = mock_sse("x");
    let f = fixture("show-running", &format!("http://127.0.0.1:{port}/v1"));
    let mut store = f.shared.store(&f.cfg).expect("store");
    let sid = store
        .create_session(&f.tree.work().to_string_lossy(), SessionOptions::default())
        .expect("session");
    drop(store);
    assert_eq!(show_state(&f, &sid), "idle");
    let job = "j-show-running-1";
    crate::kernel::jobs::remove(job);
    assert!(crate::kernel::jobs::register(
        crate::kernel::jobs::JobSpec {
            id: job.to_owned(),
            kind: crate::kernel::jobs::JobKind::Bash,
            state: crate::kernel::jobs::JobState::Running,
            name: "sleep".to_owned(),
            notify: true,
            owner_sid: sid.clone(),
            timeout_ms: None
        }
    ));
    assert_eq!(
        show_state(&f, &sid),
        "running",
        "live notify job shows running"
    );
    assert!(crate::kernel::jobs::transition(
        job,
        crate::kernel::jobs::JobState::Done
    ));
    assert_eq!(show_state(&f, &sid), "idle", "done job no longer running");
    crate::kernel::jobs::remove(job);
    let quiet = "j-show-running-2";
    assert!(crate::kernel::jobs::register(
        crate::kernel::jobs::JobSpec {
            id: quiet.to_owned(),
            kind: crate::kernel::jobs::JobKind::Bash,
            state: crate::kernel::jobs::JobState::Running,
            name: "sleep".to_owned(),
            notify: false,
            owner_sid: sid.clone(),
            timeout_ms: None
        }
    ));
    assert_eq!(
        show_state(&f, &sid),
        "idle",
        "notify=false live job does not prop running"
    );
    crate::kernel::jobs::remove(quiet);
}
