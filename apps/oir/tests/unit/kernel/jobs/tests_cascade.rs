//! Owner-tree kill cascade (OIR-180 Step 6): children killed before the
//! owner, stale pending results discarded, exactly one cancelled report.
use super::tests::{job_spec, settle_cancelled, settle_done};
use super::*;
use crate::kernel::mcp::tests::fixtures::pid_alive;
use std::time::{Duration, Instant};
fn agent_completed(parent: &str, job: &str) -> CompletedAgent {
    crate::kernel::mcp::tests::fixtures::completed_agent(parent, job, "REPORT")
}
async fn wait_for(cond: impl Fn() -> bool, msg: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !cond() {
        assert!(Instant::now() < deadline, "{msg}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
async fn wait_bash_running(id: &str, owner: &str) {
    wait_for(
        || get(id).is_some_and(|d| d.owner_sid == owner && d.state == JobState::Running),
        "bash row never mirrored",
    )
    .await;
}
fn running_agent(id: &str, owner: &str) -> JobSpec {
    job_spec(id, JobKind::Agent, JobState::Running, owner, true, None)
}
fn spawn_bash(cmd: &str, owner: &str, notify: bool) -> crate::tools::shell::JobHandle {
    let session_owner = owner.to_owned();
    crate::tools::shell::spawn_background(cmd, &std::env::temp_dir(), Some(session_owner), notify)
        .expect("spawn bash")
}
#[tokio::test]
async fn cascade_cases() {
    let base = format!("cascade-{}", std::process::id());
    let root = format!("{base}-root");
    let child = format!("{base}-child");
    remove(&child);
    let _ = take_completed(&root);
    drop_pending_wake(&child);
    assert!(register(running_agent(&child, &root)));
    let token = tokio_util::sync::CancellationToken::new();
    set_cancel(&child, token.clone());
    set_steer_handle(&child, std::sync::Arc::new(|_| {}));
    // Stale pending report for the child job must be discarded before kill.
    enqueue_completed(agent_completed(&root, &child));
    assert!(has_pending_wake(&root));
    let handle = spawn_bash("printf started; sleep 30", &child, false);
    wait_bash_running(&handle.id, &child).await;
    kill_owned_recursive(&root, JobOutcome::Killed);
    assert!(token.is_cancelled(), "agent child token cancelled");
    assert!(steer_handle(&child).is_none(), "agent steer handle cleared");
    let __a = crate::kernel::jobs::take_completed(&root).is_empty();
    assert!(__a, "stale pending report discarded");
    let __a = !has_pending_wake(&root);
    assert!(__a, "stale pending wake dropped with the discarded report");
    wait_for(
        || match get(&handle.id) {
            Some(d) if d.state == JobState::Cancelled => {
                assert_eq!(d.outcome, Some(JobOutcome::Killed));
                true
            }
            _ => false,
        },
        "bash never settled",
    )
    .await;
    #[cfg(unix)]
    {
        let __a = !pid_alive(&handle.pid.to_string());
        assert!(__a, "bash child process group survived cascade");
    }
    // The producer's own cancelled settle yields exactly one report.
    assert!(settle_cancelled(
        &child,
        JobOutcome::Killed,
        "t",
        agent_completed(&root, &child)
    ));
    assert!(has_pending_wake(&root));
    let reports = crate::kernel::jobs::take_completed(&root);
    assert_eq!(reports.len(), 1, "exactly one cancelled report");
    assert_eq!(reports[0].job_id, child);
    assert_eq!(reports[0].outcome, JobOutcome::Killed);
    // Second cascade call has no side effects.
    kill_owned_recursive(&root, JobOutcome::Killed);
    assert!(crate::kernel::jobs::take_completed(&root).is_empty());
    remove(&child);
    drop_pending_wake(&handle.id);
    let tag = format!("cascade-term-{}", std::process::id());
    let root = format!("{tag}-root");
    let finished = format!("{tag}-done");
    remove(&finished);
    let _ = take_completed(&root);
    assert!(register(running_agent(&finished, &root)));
    assert!(settle_done(
        &finished,
        JobOutcome::Ok,
        "t",
        agent_completed(&root, &finished)
    ));
    let shell_job = spawn_bash("printf done", &root, true);
    wait_for(
        || get(&shell_job.id).is_some_and(|d| d.state == JobState::Done),
        "bash never completed",
    )
    .await;
    assert!(has_pending_wake(&root));
    kill_owned_silent(&root, JobOutcome::Killed);
    let __a = crate::kernel::jobs::take_completed(&root).is_empty();
    assert!(__a, "terminal child report discarded");
    let __a = crate::tools::shell::take_completed(Some(&root)).is_empty();
    assert!(__a, "terminal bash marked notified");
    assert!(!has_pending_wake(&root));
    remove(&finished);
    drop_pending_wake(&shell_job.id);
    let child = format!("cascade-child-suppress-{}", std::process::id());
    let shell_job = spawn_bash("printf x; sleep 30", &child, true);
    wait_bash_running(&shell_job.id, &child).await;
    kill_owned_silent(&child, JobOutcome::Killed);
    let d = get(&shell_job.id).expect("row");
    assert_eq!(d.state, JobState::Cancelled);
    assert_eq!(d.outcome, Some(JobOutcome::Killed));
    let done = crate::tools::shell::take_completed(Some(&child));
    assert_eq!(done.len(), 0, "suppressed bash result: {done:?}");
    assert_eq!(wake_state(&child), WakeCheck::Quiescent);
    drop_pending_wake(&shell_job.id);
    let root = "cascade-prekill-root";
    let id = "cascade-prekill-target";
    remove(id);
    let _ = crate::kernel::jobs::take_completed(root);
    assert!(register(running_agent(id, root)));
    assert!(settle_cancelled(
        id,
        JobOutcome::Killed,
        "t",
        agent_completed(root, id)
    ));
    pre_kill(id);
    let reports = crate::kernel::jobs::take_completed(root);
    assert_eq!(reports.len(), 1, "terminal report preserved: {reports:?}");
    remove(id);
    let parent = "cascade-stopped-settle-parent";
    let id = "cascade-stopped-settle-job";
    remove(id);
    let _ = crate::kernel::jobs::take_completed(parent);
    assert!(register(running_agent(id, parent)));
    crate::kernel::jobs::mark_owner_stopped(parent);
    assert!(settle_cancelled(
        id,
        JobOutcome::Killed,
        "t",
        agent_completed(parent, id)
    ));
    crate::kernel::jobs::clear_owner_stopped(parent);
    let reports = crate::kernel::jobs::take_completed(parent);
    assert_eq!(reports.len(), 1);
    assert!(!reports[0].wake, "stopped owner report must not wake");
    assert!(!has_pending_wake(parent));
    remove(id);
}
