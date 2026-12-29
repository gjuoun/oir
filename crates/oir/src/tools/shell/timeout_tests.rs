//! Per-job timeout for background bash (OIR-180 Step 4).

use std::time::{Duration, Instant};

use super::jobs::{registry, spawn_background_with_timeout};
use super::take_completed;
use crate::kernel::jobs::{JobOutcome, JobState};

#[tokio::test]
async fn background_timeout_kills_group_and_settles_timeout() {
    let owner = format!("shell-timeout-{}", std::process::id());
    let _ = take_completed(Some(&owner));
    let started = Instant::now();
    let handle = spawn_background_with_timeout(
        "printf started; sleep 30",
        &std::env::temp_dir(),
        Some(owner.clone()),
        true,
        Some(250),
    )
    .expect("spawn");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let label = {
            let reg = registry()
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            reg.jobs
                .iter()
                .find(|j| j.id == handle.id)
                .map(|j| j.status.label())
        };
        if label.as_deref() == Some("timeout") {
            break;
        }
        assert!(Instant::now() < deadline, "job never timed out: {label:?}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    #[cfg(unix)]
    {
        let group = format!("-{}", handle.pid);
        let alive = std::process::Command::new("kill")
            .args(["-0", "--", &group])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(!alive, "process group {} survived timeout", handle.pid);
    }
    let row = crate::kernel::jobs::get(&handle.id).expect("row");
    assert_eq!(row.state, JobState::Cancelled);
    assert_eq!(row.outcome, Some(JobOutcome::Timeout));
    let done = take_completed(Some(&owner));
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].outcome, JobOutcome::Timeout);
    assert_eq!(done[0].status_label, "timeout");
    assert!(done[0].tail.contains("started"), "{}", done[0].tail);
}

#[tokio::test]
async fn kill_all_live_bash_kills_running_groups_and_settles() {
    if std::env::var("OIR_KILLALL_CHILD").is_err() {
        let exe = std::env::current_exe().expect("current exe");
        let status = std::process::Command::new(exe)
            .args([
                "--exact",
                "tools::shell::timeout_tests::kill_all_live_bash_kills_running_groups_and_settles",
                "--nocapture",
            ])
            .env("OIR_KILLALL_CHILD", "1")
            .status()
            .expect("spawn child test");
        assert!(status.success(), "isolated kill_all test failed");
        return;
    }
    let owner = format!("shell-killall-{}", std::process::id());
    let handle = spawn_background_with_timeout(
        "printf started; sleep 30",
        &std::env::temp_dir(),
        Some(owner),
        false,
        None,
    )
    .expect("spawn");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if crate::kernel::jobs::get(&handle.id).is_some_and(|d| d.state == JobState::Running) {
            break;
        }
        assert!(Instant::now() < deadline, "job not mirrored");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    crate::tools::shell::kill_all_live_bash();
    let row = crate::kernel::jobs::get(&handle.id).expect("row");
    assert_eq!(row.state, JobState::Cancelled);
    assert_eq!(row.outcome, Some(JobOutcome::Killed));
    #[cfg(unix)]
    {
        let group = format!("-{}", handle.pid);
        let alive = std::process::Command::new("kill")
            .args(["-0", "--", &group])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(!alive, "process group {} survived kill_all", handle.pid);
    }
}

#[tokio::test]
async fn foreground_abort_leaves_no_pending_wake_or_result() {
    use crate::kernel::jobs::{JobKind, WakeCheck};
    let owner = format!("shell-fg-abort-{}", std::process::id());
    let task_owner = owner.clone();
    let handle = tokio::spawn(async move {
        let dir = std::env::temp_dir();
        let _ = crate::tools::shell::run_blocking(
            "printf hi; sleep 0.25",
            &dir,
            Some(task_owner),
            30_000,
            None,
        )
        .await;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if crate::kernel::jobs::list_for_owner(&owner)
            .iter()
            .any(|r| r.kind == JobKind::Bash && r.state == JobState::Running)
        {
            break;
        }
        assert!(Instant::now() < deadline, "foreground row never registered");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    handle.abort();
    let _ = handle.await;
    loop {
        if let Some(row) = crate::kernel::jobs::list_for_owner(&owner)
            .iter()
            .find(|r| r.kind == JobKind::Bash)
            && row.state == JobState::Done
        {
            break;
        }
        assert!(Instant::now() < deadline, "foreground row never settled");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        crate::kernel::jobs::wake_state(&owner),
        WakeCheck::Quiescent
    );
    assert!(take_completed(Some(&owner)).is_empty(), "no bash-result");
}

#[tokio::test]
async fn stopped_owner_rejects_new_spawn() {
    let owner = format!("shell-stopped-owner-{}", std::process::id());
    crate::kernel::jobs::mark_owner_stopped(&owner);
    let res = spawn_background_with_timeout(
        "printf x",
        &std::env::temp_dir(),
        Some(owner.clone()),
        true,
        None,
    );
    crate::kernel::jobs::clear_owner_stopped(&owner);
    let err = res.expect_err("stopped owner must reject push_job");
    assert!(err.contains("stopped"), "{err}");
}

#[tokio::test]
async fn external_kill_wins_over_timeout_watchdog() {
    let owner = format!("shell-kill-race-{}", std::process::id());
    let handle = spawn_background_with_timeout(
        "printf x; sleep 30",
        &std::env::temp_dir(),
        Some(owner.clone()),
        false,
        Some(300),
    )
    .expect("spawn");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if crate::kernel::jobs::get(&handle.id).is_some_and(|d| d.state == JobState::Running) {
            break;
        }
        assert!(Instant::now() < deadline, "row missing");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(crate::tools::shell::kill_for_owner(
        &owner, &handle.id, false
    ));
    let d = crate::kernel::jobs::get(&handle.id).expect("row");
    assert_eq!(d.state, JobState::Cancelled);
    assert_eq!(d.outcome, Some(JobOutcome::Killed));
    tokio::time::sleep(Duration::from_millis(400)).await;
    let d = crate::kernel::jobs::get(&handle.id).expect("row");
    assert_eq!(
        d.outcome,
        Some(JobOutcome::Killed),
        "timeout must not override kill"
    );
    crate::kernel::jobs::drop_pending_wake(&handle.id);
}

#[tokio::test]
async fn promoted_foreground_is_background_for_stop_kill() {
    let owner = format!("shell-promoted-stop-{}", std::process::id());
    let _ = take_completed(Some(&owner));
    let dir = std::env::temp_dir();
    let res = crate::tools::shell::run_blocking(
        "printf started; sleep 30",
        &dir,
        Some(owner.clone()),
        150,
        None,
    )
    .await
    .expect("run_blocking");
    let id = match res {
        crate::tools::shell::BlockingResult::Background { handle, .. } => handle.id,
        _ => panic!("expected promotion"),
    };
    assert!(crate::tools::shell::kill_for_owner(&owner, &id, false));
    let done = take_completed(Some(&owner));
    assert_eq!(done.len(), 1, "promoted job keeps bash-result: {done:?}");
    assert_eq!(done[0].outcome, JobOutcome::Killed);
    crate::kernel::jobs::drop_pending_wake(&id);
}
