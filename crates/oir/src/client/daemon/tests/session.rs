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
fn dropping_lease_clears_leftover_steer_and_queue() {
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("s1").expect("begin");
    assert!(sessions.steer("s1", "late steer".to_owned()));
    assert_eq!(
        sessions.enqueue_control("s1", "late queue".to_owned(), false, true),
        super::ControlPush::Running
    );
    drop(lease);
    assert!(!sessions.is_running("s1"));
    let again = sessions.begin_run("s1").expect("re-begin");
    assert!(sessions.next_or_finish("s1", again.id).is_none());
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
    assert_eq!(
        sessions.enqueue_control("s1", "one".to_owned(), false, true),
        super::ControlPush::Running
    );
    assert_eq!(
        sessions.enqueue_control("s1", "two".to_owned(), false, true),
        super::ControlPush::Running
    );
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

#[test]
fn session_run_factory_lease_token_steer_and_exclusivity() {
    use super::session_run_factory;
    use tokio_util::sync::CancellationToken;
    let sessions = Arc::new(Sessions::default());
    let factory = session_run_factory(sessions.clone());
    let parent = CancellationToken::new();
    let lease = factory("sf1", &parent).expect("lease");
    assert!(sessions.is_running("sf1"));
    match factory("sf1", &parent) {
        Err(m) => assert!(m.contains("already running"), "{m}"),
        Ok(_) => panic!("second factory lease must fail"),
    }
    lease.push_steer("focus".to_owned());
    assert_eq!(lease.steer_source().take(), vec!["focus".to_owned()]);
    parent.cancel();
    assert!(
        lease.token().is_cancelled(),
        "lease token is a child of the parent token"
    );
    drop(lease);
    assert!(!sessions.is_running("sf1"));
    let lease2 = factory("sf1", &CancellationToken::new()).expect("reacquire after drop");
    assert!(sessions.is_running("sf1"));
    drop(lease2);
    assert!(!sessions.is_running("sf1"));
}
