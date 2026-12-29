//! Owner-tree kill cascade (OIR-180 Step 6): children killed before the
//! owner, stale pending results discarded, exactly one cancelled report.

use std::time::{Duration, Instant};

use super::*;
use crate::kernel::llm::Usage;

fn agent_completed(parent: &str, job: &str) -> CompletedAgent {
    CompletedAgent {
        parent_sid: parent.to_owned(),
        job_id: job.to_owned(),
        template_name: "worker".to_owned(),
        template_description: "test worker".to_owned(),
        status: "cancelled".to_owned(),
        name: String::new(),
        outcome: JobOutcome::Killed,
        content: "REPORT".to_owned(),
        report_path: String::new(),
        usage: Usage::default(),
        wake: true,
    }
}

async fn wait_bash_running(id: &str, owner: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if crate::kernel::jobs::get(id)
            .is_some_and(|d| d.owner_sid == owner && d.state == JobState::Running)
        {
            return;
        }
        assert!(Instant::now() < deadline, "bash row never mirrored");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

#[tokio::test]
async fn cascade_kills_children_first_discards_pending_and_settles_once() {
    let base = format!("cascade-{}", std::process::id());
    let root = format!("{base}-root");
    let child = format!("{base}-child");
    remove(&child);
    let _ = take_completed(&root);
    drop_pending_wake(&child);
    assert!(register(JobSpec {
        id: child.clone(),
        kind: JobKind::Agent,
        state: JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: root.clone(),
        timeout_ms: None,
    }));
    let token = tokio_util::sync::CancellationToken::new();
    set_cancel(&child, token.clone());
    set_steer_handle(&child, std::sync::Arc::new(|_| {}));
    // Stale pending report for the child job must be discarded before kill.
    enqueue_completed(agent_completed(&root, &child));
    assert!(has_pending_wake(&root));
    let handle = crate::tools::shell::spawn_background(
        "printf started; sleep 30",
        &std::env::temp_dir(),
        Some(child.clone()),
        false,
    )
    .expect("spawn bash child");
    wait_bash_running(&handle.id, &child).await;
    kill_owned_recursive(&root, JobOutcome::Killed);
    assert!(token.is_cancelled(), "agent child token cancelled");
    assert!(steer_handle(&child).is_none(), "agent steer handle cleared");
    assert!(
        crate::kernel::jobs::take_completed(&root).is_empty(),
        "stale pending report discarded"
    );
    assert!(
        !has_pending_wake(&root),
        "stale pending wake dropped with the discarded report"
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let d = get(&handle.id).expect("bash row");
        if d.state == JobState::Cancelled {
            assert_eq!(d.outcome, Some(JobOutcome::Killed));
            break;
        }
        assert!(Instant::now() < deadline, "bash never settled: {d:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    #[cfg(unix)]
    {
        let group = format!("-{}", handle.pid);
        let alive = std::process::Command::new("kill")
            .args(["-0", "--", &group])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(!alive, "bash child process group survived cascade");
    }
    // The producer's own cancelled settle yields exactly one report.
    assert!(settle_agent(
        &child,
        JobState::Cancelled,
        JobOutcome::Killed,
        "t".to_owned(),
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
}

#[tokio::test]
async fn cascade_discards_terminal_child_reports_and_shell_notified() {
    let tag = format!("cascade-term-{}", std::process::id());
    let root = format!("{tag}-root");
    let finished = format!("{tag}-done");
    remove(&finished);
    let _ = take_completed(&root);
    assert!(register(JobSpec {
        id: finished.clone(),
        kind: JobKind::Agent,
        state: JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: root.clone(),
        timeout_ms: None,
    }));
    assert!(settle_agent(
        &finished,
        JobState::Done,
        JobOutcome::Ok,
        "t".to_owned(),
        agent_completed(&root, &finished)
    ));
    let bash = crate::tools::shell::spawn_background(
        "printf done",
        &std::env::temp_dir(),
        Some(root.clone()),
        true,
    )
    .expect("bash");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if get(&bash.id).is_some_and(|d| d.state == JobState::Done) {
            break;
        }
        assert!(Instant::now() < deadline, "bash never completed");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(has_pending_wake(&root));
    kill_owned_silent(&root, JobOutcome::Killed);
    assert!(
        crate::kernel::jobs::take_completed(&root).is_empty(),
        "terminal child report discarded"
    );
    assert!(
        crate::tools::shell::take_completed(Some(&root)).is_empty(),
        "terminal bash marked notified"
    );
    assert!(!has_pending_wake(&root));
    remove(&finished);
    drop_pending_wake(&bash.id);
}

#[tokio::test]
async fn child_session_silent_cascade_suppresses_bash_notify_and_wake() {
    let child = format!("cascade-child-suppress-{}", std::process::id());
    let bash = crate::tools::shell::spawn_background(
        "printf x; sleep 30",
        &std::env::temp_dir(),
        Some(child.clone()),
        true,
    )
    .expect("spawn");
    wait_bash_running(&bash.id, &child).await;
    kill_owned_silent(&child, JobOutcome::Killed);
    let d = get(&bash.id).expect("row");
    assert_eq!(d.state, JobState::Cancelled);
    assert_eq!(d.outcome, Some(JobOutcome::Killed));
    let done = crate::tools::shell::take_completed(Some(&child));
    assert_eq!(done.len(), 0, "suppressed bash result: {done:?}");
    assert_eq!(wake_state(&child), WakeCheck::Quiescent);
    drop_pending_wake(&bash.id);
}

#[test]
fn pre_kill_keeps_terminal_report() {
    let root = "cascade-prekill-root";
    let id = "cascade-prekill-target";
    remove(id);
    let _ = crate::kernel::jobs::take_completed(root);
    assert!(register(JobSpec {
        id: id.to_owned(),
        kind: JobKind::Agent,
        state: JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: root.to_owned(),
        timeout_ms: None,
    }));
    assert!(settle_agent(
        id,
        JobState::Cancelled,
        JobOutcome::Killed,
        "t".to_owned(),
        agent_completed(root, id)
    ));
    pre_kill(id);
    let reports = crate::kernel::jobs::take_completed(root);
    assert_eq!(reports.len(), 1, "terminal report preserved: {reports:?}");
    remove(id);
}

#[test]
fn settle_agent_clears_wake_for_stopped_owner_in_lock() {
    let parent = "cascade-stopped-settle-parent";
    let id = "cascade-stopped-settle-job";
    remove(id);
    let _ = crate::kernel::jobs::take_completed(parent);
    assert!(register(JobSpec {
        id: id.to_owned(),
        kind: JobKind::Agent,
        state: JobState::Running,
        name: String::new(),
        notify: true,
        owner_sid: parent.to_owned(),
        timeout_ms: None,
    }));
    crate::kernel::jobs::mark_owner_stopped(parent);
    assert!(settle_agent(
        id,
        JobState::Cancelled,
        JobOutcome::Killed,
        "t".to_owned(),
        agent_completed(parent, id)
    ));
    crate::kernel::jobs::clear_owner_stopped(parent);
    let reports = crate::kernel::jobs::take_completed(parent);
    assert_eq!(reports.len(), 1);
    assert!(!reports[0].wake, "stopped owner report must not wake");
    assert!(!has_pending_wake(parent));
    remove(id);
}
