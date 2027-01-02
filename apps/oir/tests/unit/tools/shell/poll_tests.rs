use super::poll::{reset_poll_count, window_snapshot};
use super::{poll_limit_hit, record_tool_call};
use serde_json::json;
fn poll_sid(tag: &str) -> String {
    format!("{tag}-{}", std::process::id())
}
fn record_n(sid: &str, n: usize, is_poll: bool) {
    for _ in 0..n {
        record_tool_call(sid, is_poll);
    }
}
#[test]
fn fifth_query_rejected_when_agent_notify_job_running() {
    let sid = poll_sid("shell-poll-agent-trigger");
    let job_id = "shell-poll-agent-j1";
    crate::kernel::jobs::remove(job_id);
    crate::kernel::jobs::register(crate::kernel::jobs::JobSpec {
        id: job_id.to_owned(),
        kind: crate::kernel::jobs::JobKind::Agent,
        state: crate::kernel::jobs::JobState::Queued,
        name: String::new(),
        notify: true,
        owner_sid: sid.clone(),
        timeout_ms: None,
    });
    reset_poll_count(&sid);
    for i in 0..4 {
        let r = crate::kernel::turn::job_list(&sid);
        assert!(r.is_ok(), "poll {i} passes: {r:?}");
    }
    let fifth = crate::kernel::turn::job_list(&sid);
    assert_eq!(
        fifth,
        Err(super::POLL_LIMIT_TEXT.to_owned()),
        "5th rejected"
    );
    crate::kernel::jobs::remove(job_id);
    reset_poll_count(&sid);
}
#[test]
fn shell_poll_window_cases() {
    // Trips on the fifth poll in the window.
    let sid = poll_sid("shell-poll-window");
    reset_poll_count(&sid);
    assert!(!poll_limit_hit(&sid));
    record_n(&sid, 4, true);
    assert!(!poll_limit_hit(&sid), "4 polls pass");
    record_n(&sid, 1, true);
    assert!(poll_limit_hit(&sid), "5th poll hits the limit");
    reset_poll_count(&sid);
    assert!(!poll_limit_hit(&sid));
    // Non-consecutive polls count; sliding the window out clears the trip.
    let sid = poll_sid("shell-poll-nonconsecutive");
    reset_poll_count(&sid);
    for _ in 0..4 {
        record_tool_call(&sid, true);
        record_tool_call(&sid, false);
    }
    assert!(!poll_limit_hit(&sid));
    record_tool_call(&sid, true);
    let __a = poll_limit_hit(&sid);
    assert!(__a, "5 non-consecutive polls in window trip");
    record_n(&sid, 8, false);
    assert!(!poll_limit_hit(&sid), "counts fall as polls slide out");
    reset_poll_count(&sid);
    // Only the last ten calls are kept.
    let sid = poll_sid("shell-poll-window10");
    reset_poll_count(&sid);
    record_n(&sid, 5, true);
    assert!(poll_limit_hit(&sid));
    record_n(&sid, 10, false);
    assert_eq!(window_snapshot(&sid), vec![false; 10]);
    assert!(!poll_limit_hit(&sid));
    reset_poll_count(&sid);
}
#[test]
fn is_job_query_predicate_by_tool_name() {
    use super::poll::is_job_query;
    // (tool, args, expected): action-like input never changes the predicate.
    let cases: &[(&str, serde_json::Value, bool)] = &[
        ("job_list", json!({}), true),
        ("job_list", json!({"action": "kill"}), true),
        ("job_status", json!({"job_id": "j1"}), true),
        ("job_status", json!({"action": "other"}), true),
        ("job_status", json!({}), true),
        ("job_kill", json!({"job_id": "j1"}), false),
        ("job_kill", json!({"action": "list"}), false),
        ("bash", json!({"action": "list"}), false),
    ];
    for (name, args, expected) in cases {
        assert_eq!(is_job_query(name, args), *expected, "{name} {args}");
    }
}
