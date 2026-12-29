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
    use super::super::session_lease::session_run_factory;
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

#[tokio::test]
async fn changed_wakes_and_pop_next_queue_before_steer_without_finish() {
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("s1").expect("begin");
    let changed = sessions.changed();
    let mut notified = Box::pin(changed.notified());
    notified.as_mut().enable();
    assert_eq!(
        sessions.enqueue_control("s1", "q1".to_owned(), false, true),
        super::ControlPush::Running
    );
    assert!(sessions.steer("s1", "st1".to_owned()));
    tokio::time::timeout(std::time::Duration::from_secs(1), &mut notified)
        .await
        .expect("changed wakes waiter");
    assert_eq!(sessions.queue_len("s1"), 1);
    assert_eq!(sessions.steer_len("s1"), 1);
    assert_eq!(
        sessions.pop_next("s1", lease.id).as_deref(),
        Some("q1"),
        "queue before steer"
    );
    assert!(
        sessions.is_running("s1"),
        "pop_next does not finish the run"
    );
    assert_eq!(sessions.pop_next("s1", lease.id).as_deref(), Some("st1"));
    assert!(sessions.pop_next("s1", lease.id).is_none());
    assert!(sessions.is_running("s1"));
    assert!(sessions.stop("s1").is_ok());
    assert!(sessions.is_stopped("s1"), "stop records stopped");
    drop(lease);
    assert!(sessions.is_stopped("s1"), "stopped survives slot removal");
    let lease2 = sessions.begin_run("s1").expect("re-begin");
    assert!(!sessions.is_stopped("s1"), "begin_run clears stopped");
    drop(lease2);
}

#[test]
fn vec_steer_peek_len_tracks_queue_and_daemon_lease_pending() {
    let vs = crate::kernel::turn::VecSteer::default();
    let q = vs.source();
    assert_eq!(q.peek_len(), 0);
    vs.push("a");
    vs.push("b");
    assert_eq!(q.peek_len(), 2);
    assert_eq!(q.take().len(), 2);
    assert_eq!(q.peek_len(), 0);
    let sessions = Arc::new(Sessions::default());
    let factory = super::super::session_lease::session_run_factory(sessions.clone());
    let lease = factory("sp1", &tokio_util::sync::CancellationToken::new()).expect("lease");
    assert_eq!(lease.steer_source().peek_len(), 0);
    lease.push_steer("x".to_owned());
    assert_eq!(
        lease.steer_source().peek_len(),
        1,
        "only steer counted for child lease"
    );
    assert!(lease.steer_changed().is_some());
}

#[test]
fn next_or_finish_after_release_preserves_queue_idle() {
    use super::super::session_finish::NextStep;
    let sessions = Arc::new(Sessions::default());
    let lease = sessions.begin_run("g1").expect("begin");
    assert!(sessions.release_if_quiescent("g1", lease.id));
    sessions.queue_idle("g1", "follow-up".to_owned());
    // Logged guard: the released run id no longer owns the slot, so
    // finishing must not delete the queue_idle follow-up.
    assert!(matches!(
        sessions.next_or_finish_if_quiescent("g1", lease.id),
        NextStep::Finish
    ));
    assert_eq!(sessions.queue_len("g1"), 1, "queue_idle survives");
    drop(lease);
    assert_eq!(sessions.queue_len("g1"), 1, "stale lease drop keeps it too");
    let lease2 = sessions.begin_run("g1").expect("re-begin");
    assert_eq!(
        sessions.pop_next("g1", lease2.id).as_deref(),
        Some("follow-up")
    );
    drop(lease2);
}

#[test]
fn daemon_lease_steer_after_release_orphans_no_queue_and_rerun_exits() {
    use super::super::session_lease::session_run_factory;
    let sessions = Arc::new(Sessions::default());
    let factory = session_run_factory(sessions.clone());
    let parent = tokio_util::sync::CancellationToken::new();
    let lease = factory("n1", &parent).expect("lease");
    lease.push_steer("before".to_owned());
    assert!(!lease.release_if_idle(), "pending steer blocks release");
    assert_eq!(lease.steer_source().take(), vec!["before".to_owned()]);
    assert!(lease.release_if_idle(), "quiescent release");
    // N1 race: a steer through the still-held lease after release
    // must not land in slot.queue (never drained by a child lease).
    lease.push_steer("late".to_owned());
    assert_eq!(sessions.queue_len("n1"), 0, "no orphan queue entry");
    assert_eq!(sessions.steer_len("n1"), 0);
    assert!(!sessions.is_running("n1"));
    drop(lease);
    // Rerun: a fresh lease releases immediately instead of looping
    // forever on the orphaned queue entry.
    let lease2 = factory("n1", &parent).expect("rerun lease");
    assert_eq!(lease2.steer_source().peek_len(), 0);
    assert!(lease2.release_if_idle(), "rerun exits quiescent");
    drop(lease2);
}

#[tokio::test]
async fn stop_succeeds_with_only_live_notify_false_job_and_kills_it() {
    let sessions = Arc::new(Sessions::default());
    let sid = format!("stop-jobs-{}", std::process::id());
    let job = crate::tools::shell::spawn_background(
        "printf started; sleep 30",
        &std::env::temp_dir(),
        Some(sid.clone()),
        false,
    )
    .expect("spawn");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if crate::kernel::jobs::get(&job.id).is_some_and(|d| {
            d.owner_sid == sid && d.state == crate::kernel::jobs::JobState::Running
        }) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "job not mirrored");
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    assert!(sessions.stop(&sid).is_ok(), "stop with only a live job ok");
    assert!(sessions.is_stopped(&sid));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let d = crate::kernel::jobs::get(&job.id).expect("row");
        if d.state == crate::kernel::jobs::JobState::Cancelled {
            assert_eq!(d.outcome, Some(crate::kernel::jobs::JobOutcome::Killed));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "job not killed: {d:?}"
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    crate::kernel::jobs::remove(&job.id);
}
