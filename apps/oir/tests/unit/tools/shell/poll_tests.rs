use super::poll::{reset_poll_count, window_snapshot};
use super::process::process;
use super::{poll_limit_hit, record_tool_call};
use crate::tools::ToolCtx;
use serde_json::json;
fn poll_sid(tag: &str) -> String {
    format!("{tag}-{}", std::process::id())
}
fn ctx_for(sid: &str) -> ToolCtx {
    ToolCtx {
        cwd: std::env::temp_dir(),
        session: Some(sid.to_owned()),
        ..ToolCtx::default()
    }
}
fn record_n(sid: &str, n: usize, is_poll: bool) {
    for _ in 0..n {
        record_tool_call(sid, is_poll);
    }
}
#[tokio::test]
async fn fifth_query_rejected_when_agent_notify_job_running() {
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
    let ctx = ctx_for(&sid);
    for i in 0..4 {
        let out = process(&json!({"action": "list"}), &ctx).await;
        assert!(!out.is_error, "poll {i} passes: {}", out.content);
    }
    let fifth = process(&json!({"action": "list"}), &ctx).await;
    let __a = fifth.is_error && fifth.content.contains("poll limit reached (5 job queries");
    assert!(__a, "5th rejected: {}", fifth.content);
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
fn is_job_query_predicate_by_name_and_action() {
    use super::poll::is_job_query;
    // (tool, args, expected)
    let cases: &[(&str, serde_json::Value, bool)] = &[
        ("job_list", json!({}), true),
        ("job_status", json!({"job_id": "j1"}), true),
        ("job_kill", json!({"job_id": "j1"}), false),
        ("process", json!({"action": "list"}), true),
        ("process", json!({"action": "status"}), true),
        ("process", json!({"action": "kill"}), false),
        ("process", json!({}), false),
        ("bash", json!({"action": "list"}), false),
    ];
    for (name, args, expected) in cases {
        assert_eq!(is_job_query(name, args), *expected, "{name} {args}");
    }
}
