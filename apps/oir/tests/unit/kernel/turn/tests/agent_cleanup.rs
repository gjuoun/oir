use super::*;
use crate::kernel::jobs::{JobKind, JobOutcome, JobState};
#[tokio::test]
async fn agent_settle_kills_notify_false_child_jobs_before_report() {
    let mut fx = fixture("agent-cleanup-notify-false");
    let bash_args =
        json!({"command": "printf bg; sleep 30", "background": true, "notify": false}).to_string();
    let (base, _bodies, server) =
        counted_mock(vec![tc("call_bg", "bash", &bash_args), tr("CHILD DONE")]);
    let cancel = CancellationToken::new();
    let (child_id, submitted) = prep_and_submit_default(
        &mut fx,
        "call_cleanup",
        &json!({"preset":
    "worker", "task": "background work"}),
        &cancel,
        &opts_for(&base),
    )
    .await
    .expect("prepare");
    assert!(submitted);
    let report = poll_report(&fx.sid, &child_id).await;
    has(&report.content, "CHILD DONE");
    let rows: Vec<_> = jobs::list_for_owner(&child_id);
    let child_bash = rows
        .iter()
        .find(|r| r.kind == JobKind::Bash)
        .expect("child bash row");
    assert_eq!(child_bash.state, JobState::Cancelled);
    let d = jobs::get(&child_bash.id).expect("detail");
    assert_eq!(d.outcome, Some(JobOutcome::Killed));
    assert_eq!(jobs::take_completed(&fx.sid).len(), 0);
    jobs::remove(&child_id);
    server.abort();
}
#[tokio::test]
async fn agent_timeout_kills_foreground_bash_child_quickly() {
    let mut fx = fixture("agent-timeout-fg-bash");
    let bash_args = json!({"command": "printf hi; sleep 30"}).to_string();
    let (base, _bodies, server) =
        counted_mock(vec![tc("call_fg", "bash", &bash_args), tr("NEVER")]);
    let cancel = CancellationToken::new();
    let started = Instant::now();
    let (child_id, submitted) = prep_and_submit_default(
        &mut fx,
        "call_fg_timeout",
        &json!({"preset": "worker", "task": "fg work", "timeout_ms": 250}),
        &cancel,
        &opts_for(&base),
    )
    .await
    .expect("prepare");
    assert!(submitted);
    let report = poll_report_for(&fx.sid, &child_id, 8, "fg timeout report").await;
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(report.status, "timeout");
    assert_eq!(report.outcome, JobOutcome::Timeout);
    let rows = jobs::list_for_owner(&child_id);
    let fg_row = rows
        .iter()
        .find(|r| r.kind == JobKind::Bash)
        .expect("child bash row");
    assert_eq!(fg_row.state, JobState::Cancelled);
    jobs::remove(&child_id);
    server.abort();
}
#[test]
fn agent_rejects_huge_timeout_ms() {
    let templates = test_templates();
    let err = subagent::parse_agent_request_for(
        subagent::PROMPT_NAME,
        &json!({"preset": "worker",
    "task": "x", "timeout_ms": u64::MAX}),
        templates.as_slice(),
    )
    .expect_err("huge timeout must be rejected");
    has(&err.to_string(), "timeout_ms");
}
