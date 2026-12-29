use super::poll::reset_poll_count;
use super::poll::window_snapshot;
use super::process::process;
use super::{poll_limit_hit, record_tool_call};
use crate::tools::ToolCtx;
use serde_json::json;

#[tokio::test]
async fn fifth_query_rejected_when_agent_notify_job_running() {
    let sid = format!("shell-poll-agent-trigger-{}", std::process::id());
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
    let ctx = ToolCtx {
        cwd: std::env::temp_dir(),
        session: Some(sid.clone()),
        ..ToolCtx::default()
    };
    for i in 0..4 {
        let out = process(&json!({"action": "list"}), &ctx).await;
        assert!(!out.is_error, "poll {i} passes: {}", out.content);
    }
    let fifth = process(&json!({"action": "list"}), &ctx).await;
    assert!(
        fifth.is_error && fifth.content.contains("poll limit reached (5 job queries"),
        "5th rejected: {}",
        fifth.content
    );
    crate::kernel::jobs::remove(job_id);
    reset_poll_count(&sid);
}

#[test]
fn shell_poll_window_trips_on_five_polls_in_ten() {
    let sid = format!("shell-poll-window-{}", std::process::id());
    reset_poll_count(&sid);
    assert!(!poll_limit_hit(&sid));
    for _ in 0..4 {
        record_tool_call(&sid, true);
    }
    assert!(!poll_limit_hit(&sid), "4 polls pass");
    record_tool_call(&sid, true);
    assert!(poll_limit_hit(&sid), "5th poll hits the limit");
    reset_poll_count(&sid);
    assert!(!poll_limit_hit(&sid));
}

#[test]
fn shell_poll_window_counts_non_consecutive_polls_and_slides_out() {
    let sid = format!("shell-poll-nonconsecutive-{}", std::process::id());
    reset_poll_count(&sid);
    // 4 polls interleaved with non-polls: no trip yet.
    for _ in 0..4 {
        record_tool_call(&sid, true);
        record_tool_call(&sid, false);
    }
    assert!(!poll_limit_hit(&sid));
    record_tool_call(&sid, true);
    assert!(
        poll_limit_hit(&sid),
        "5 non-consecutive polls in window trip"
    );
    // Slide the old polls out of the 10-window.
    for _ in 0..8 {
        record_tool_call(&sid, false);
    }
    assert!(!poll_limit_hit(&sid), "counts fall as polls slide out");
    reset_poll_count(&sid);
}

#[test]
fn shell_poll_window_keeps_last_ten_calls() {
    let sid = format!("shell-poll-window10-{}", std::process::id());
    reset_poll_count(&sid);
    for _ in 0..5 {
        record_tool_call(&sid, true);
    }
    assert!(poll_limit_hit(&sid));
    for _ in 0..10 {
        record_tool_call(&sid, false);
    }
    assert_eq!(window_snapshot(&sid), vec![false; 10]);
    assert!(!poll_limit_hit(&sid));
    reset_poll_count(&sid);
}

#[test]
fn is_job_query_predicate_by_name_and_action() {
    use super::poll::is_job_query;
    assert!(is_job_query("job_list", &json!({})));
    assert!(is_job_query("job_status", &json!({"job_id": "j1"})));
    assert!(!is_job_query("job_kill", &json!({"job_id": "j1"})));
    assert!(is_job_query("process", &json!({"action": "list"})));
    assert!(is_job_query("process", &json!({"action": "status"})));
    assert!(!is_job_query("process", &json!({"action": "kill"})));
    assert!(!is_job_query("process", &json!({})));
    assert!(!is_job_query("bash", &json!({"action": "list"})));
}
