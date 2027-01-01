//! Running-child control tests (split from session_control tests
//! for the 300-line gate): steer enters the slot, queue is refused.
use super::tests::{assert_refused, ctrl, fixture, mock_sse, new_child, new_session, show_state};
use crate::client::daemon::proto::{Line, Request};
#[test]
fn running_child_session_steer_enters_its_slot() {
    let (port, _bodies) = mock_sse("plain answer");
    let f = fixture("child-running", &format!("http://127.0.0.1:{port}/v1"));
    let parent = new_session(&f);
    let child = new_child(&f, &parent, None);
    let _lease = f.shared.sessions.begin_run(&child).expect("lease");
    let line = ctrl(
        &f,
        &Request::Steer {
            session_id: child.clone(),
            text: "focus".to_owned(),
        },
    );
    assert!(matches!(line, Line::Ack { .. }), "{line:?}");
    let __a = f.shared.sessions.take_steer(&child);
    assert_eq!(__a, vec!["focus".to_owned()]);
}
#[test]
fn running_child_session_queue_rejected_steer_still_ok() {
    let (port, _b) = mock_sse("x");
    let f = fixture("child-run-queue", &format!("http://127.0.0.1:{port}/v1"));
    let parent = new_session(&f);
    let child = new_child(&f, &parent, None);
    let lease = f.shared.sessions.begin_run(&child).expect("lease");
    assert_refused(
        &f,
        &child,
        &Request::Queue {
            session_id: child.clone(),
            text: "later".to_owned(),
        },
        &["queue", "steer"],
        false,
    );
    // assert_refused with slot_free=false does not check the queue; the
    // rejected queue text must not have been enqueued under the live lease.
    let __a = f.shared.sessions.next_or_finish(&child, lease.id).is_none();
    assert!(__a, "rejected queue text must not be enqueued");
    drop(lease);
    let lease = f.shared.sessions.begin_run(&child).expect("re-lease");
    let line = ctrl(
        &f,
        &Request::Steer {
            session_id: child.clone(),
            text: "focus".to_owned(),
        },
    );
    assert!(matches!(line, Line::Ack { .. }), "{line:?}");
    let __a = f.shared.sessions.take_steer(&child);
    assert_eq!(__a, vec!["focus".to_owned()]);
    drop(lease);
}
#[test]
fn show_state_running_with_live_notify_job_only() {
    let (port, _b) = mock_sse("x");
    let f = fixture("show-running", &format!("http://127.0.0.1:{port}/v1"));
    let sid = new_session(&f);
    assert_eq!(show_state(&f, &sid), "idle");
    // (job id, notify, expected state after registering running)
    for (job, notify, want) in [
        ("j-show-running-1", true, "running"),
        ("j-show-running-2", false, "idle"),
    ] {
        crate::kernel::jobs::remove(job);
        assert!(crate::kernel::jobs::register(
            crate::kernel::jobs::JobSpec {
                id: job.to_owned(),
                kind: crate::kernel::jobs::JobKind::Bash,
                state: crate::kernel::jobs::JobState::Running,
                name: "sleep".to_owned(),
                notify,
                owner_sid: sid.clone(),
                timeout_ms: None
            }
        ));
        assert_eq!(show_state(&f, &sid), want, "job {job} notify={notify}");
        if job == "j-show-running-1" {
            assert!(crate::kernel::jobs::transition(
                job,
                crate::kernel::jobs::JobState::Done
            ));
            assert_eq!(show_state(&f, &sid), "idle", "done job no longer running");
        }
        crate::kernel::jobs::remove(job);
    }
}
