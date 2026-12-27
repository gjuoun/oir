use std::sync::Arc;

use super::Sessions;

#[test]
fn steer_running_injects_and_take_drains() {
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("s1").expect("begin");
    assert!(sessions.is_running("s1"));
    assert!(sessions.steer("s1", "focus".to_owned()));
    assert_eq!(sessions.take_steer("s1"), vec!["focus".to_owned()]);
    assert_eq!(sessions.take_steer("s1"), Vec::<String>::new());
    drop(lease);
    assert!(!sessions.is_running("s1"));
}

#[test]
fn steer_if_running_is_atomic_and_leaves_no_slot() {
    let sessions = Arc::new(Sessions::default());
    assert!(!sessions.steer_if_running("s1", "idle".to_owned()));
    // An idle steer must not create a slot that a later run would drain.
    let lease = sessions.begin_run("s1").expect("begin");
    assert!(sessions.steer_if_running("s1", "live".to_owned()));
    assert_eq!(sessions.take_steer("s1"), vec!["live".to_owned()]);
    drop(lease);
    assert!(!sessions.is_running("s1"));
    // An idle steer after the run must not leave a slot behind.
    assert!(!sessions.steer_if_running("s1", "after".to_owned()));
    assert_eq!(sessions.take_steer("s1"), Vec::<String>::new());
}

#[test]
fn dropping_lease_clears_leftover_steer_and_queue() {
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("s1").expect("begin");
    assert!(sessions.steer("s1", "late steer".to_owned()));
    assert!(sessions.queue("s1", "late queue".to_owned()));
    drop(lease);
    assert!(!sessions.is_running("s1"));
    let again = sessions.begin_run("s1").expect("re-begin");
    assert!(sessions.next_or_finish("s1", again.id).is_none());
}

#[test]
fn steer_if_running_falls_back_when_run_is_cancelled() {
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("s1").expect("begin");
    // stop() cancels the run token but the lease is still held: a steer
    // now must report false so the caller queues it as a fallback turn.
    sessions.stop("s1").expect("stop");
    assert!(!sessions.steer_if_running("s1", "late".to_owned()));
    assert_eq!(sessions.take_steer("s1"), Vec::<String>::new());
    drop(lease);
}

#[test]
fn second_run_for_same_session_errors() {
    let sessions = Arc::new(Sessions::default());
    let _lease = sessions.begin_run("s1").expect("begin");
    let err = sessions.begin_run("s1").err().expect("must reject");
    assert!(err.contains("already running"), "{err}");
}

#[test]
fn steer_idle_behaves_like_queue() {
    let sessions = Arc::new(Sessions::default());
    assert!(!sessions.steer("s1", "idle steer".to_owned()));
    let lease = sessions.begin_run("s1").expect("begin");
    assert_eq!(
        sessions.next_or_finish("s1", lease.id).as_deref(),
        Some("idle steer")
    );
    assert!(sessions.next_or_finish("s1", lease.id).is_none());
    assert!(!sessions.is_running("s1"));
}

#[test]
fn queue_drains_in_order_then_finishes() {
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("s1").expect("begin");
    assert!(sessions.queue("s1", "one".to_owned()));
    assert!(sessions.queue("s1", "two".to_owned()));
    assert_eq!(
        sessions.next_or_finish("s1", lease.id).as_deref(),
        Some("one")
    );
    assert_eq!(
        sessions.next_or_finish("s1", lease.id).as_deref(),
        Some("two")
    );
    assert!(sessions.next_or_finish("s1", lease.id).is_none());
}

#[test]
fn stop_cancels_running_token_and_errors_when_idle() {
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("s1").expect("begin");
    assert!(sessions.stop("s1").is_ok());
    assert!(lease.token.is_cancelled());
    drop(lease);
    let err = sessions.stop("s1").unwrap_err();
    assert!(err.contains("not running"), "{err}");
    let err = sessions.stop("missing").unwrap_err();
    assert!(err.contains("not running"), "{err}");
}
