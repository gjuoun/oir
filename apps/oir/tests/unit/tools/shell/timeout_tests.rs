//! Per-job timeout for background bash (OIR-180 Step 4).
use super::jobs::{JobHandle, registry, spawn_background_with_timeout};
use super::take_completed;
use crate::kernel::jobs::{JobOutcome, JobState};
use std::time::{Duration, Instant};
fn owner(tag: &str) -> String {
    format!("{tag}-{}", std::process::id())
}
fn spawn_to(cmd: &str, own: &str, notify: bool, timeout: Option<u64>) -> JobHandle {
    spawn_background_with_timeout(
        cmd,
        &std::env::temp_dir(),
        Some(own.to_owned()),
        notify,
        timeout,
    )
    .expect("spawn")
}
async fn wait_until(msg: &str, mut pred: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if pred() {
            return;
        }
        assert!(Instant::now() < deadline, "{msg}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}
fn row_state(id: &str) -> Option<JobState> {
    crate::kernel::jobs::get(id).map(|d| d.state)
}
#[cfg(unix)]
fn group_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", "--", &format!("-{pid}")])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}
#[tokio::test]
async fn background_timeout_kills_group_and_settles_timeout() {
    let own = owner("shell-timeout");
    let _ = take_completed(Some(&own));
    let started = Instant::now();
    let handle = spawn_to("printf started; sleep 30", &own, true, Some(250));
    let id = handle.id.clone();
    wait_until("job never timed out", move || {
        let reg = registry()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        reg.jobs
            .iter()
            .find(|j| j.id == id)
            .map(|j| j.status.label())
            .as_deref()
            == Some("timeout")
    })
    .await;
    assert!(started.elapsed() < Duration::from_secs(5));
    #[cfg(unix)]
    assert!(
        !group_alive(handle.pid),
        "process group {} survived timeout",
        handle.pid
    );
    let row = crate::kernel::jobs::get(&handle.id).expect("row");
    assert_eq!(row.state, JobState::Cancelled);
    assert_eq!(row.outcome, Some(JobOutcome::Timeout));
    let done = take_completed(Some(&own));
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
    let handle = spawn_to(
        "printf started; sleep 30",
        &owner("shell-killall"),
        false,
        None,
    );
    let id = handle.id.clone();
    wait_until("job not mirrored", move || {
        row_state(&id) == Some(JobState::Running)
    })
    .await;
    crate::tools::shell::kill_all_live_bash();
    let row = crate::kernel::jobs::get(&handle.id).expect("row");
    assert_eq!(row.state, JobState::Cancelled);
    assert_eq!(row.outcome, Some(JobOutcome::Killed));
    #[cfg(unix)]
    assert!(
        !group_alive(handle.pid),
        "process group {} survived kill_all",
        handle.pid
    );
}
#[tokio::test]
async fn foreground_abort_leaves_no_pending_wake_or_result() {
    use crate::kernel::jobs::{JobKind, WakeCheck};
    let own = owner("shell-fg-abort");
    let task_owner = own.clone();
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
    let is_bash = |r: &crate::kernel::jobs::JobRow, state: JobState| {
        r.kind == JobKind::Bash && r.state == state
    };
    let own2 = own.clone();
    wait_until("foreground row never registered", move || {
        crate::kernel::jobs::list_for_owner(&own2)
            .iter()
            .any(|r| is_bash(r, JobState::Running))
    })
    .await;
    handle.abort();
    let _ = handle.await;
    let own3 = own.clone();
    wait_until("foreground row never settled", move || {
        crate::kernel::jobs::list_for_owner(&own3)
            .iter()
            .any(|r| is_bash(r, JobState::Done))
    })
    .await;
    assert_eq!(crate::kernel::jobs::wake_state(&own), WakeCheck::Quiescent);
    assert!(take_completed(Some(&own)).is_empty(), "no bash-result");
}
#[tokio::test]
async fn stopped_owner_rejects_new_spawn() {
    let own = owner("shell-stopped-owner");
    crate::kernel::jobs::mark_owner_stopped(&own);
    let __a0 = Some(own.clone());
    let res = spawn_background_with_timeout("printf x", &std::env::temp_dir(), __a0, true, None);
    crate::kernel::jobs::clear_owner_stopped(&own);
    let err = res.expect_err("stopped owner must reject push_job");
    assert!(err.contains("stopped"), "{err}");
}
#[tokio::test]
async fn external_kill_wins_over_timeout_watchdog() {
    let own = owner("shell-kill-race");
    let handle = spawn_to("printf x; sleep 30", &own, false, Some(300));
    let id = handle.id.clone();
    wait_until("row missing", move || {
        row_state(&id) == Some(JobState::Running)
    })
    .await;
    assert!(crate::tools::shell::kill_for_owner(&own, &handle.id, false));
    let d = crate::kernel::jobs::get(&handle.id).expect("row");
    assert_eq!(d.state, JobState::Cancelled);
    assert_eq!(d.outcome, Some(JobOutcome::Killed));
    tokio::time::sleep(Duration::from_millis(400)).await;
    let d = crate::kernel::jobs::get(&handle.id).expect("row");
    let __m = "timeout must not override kill";
    assert_eq!(d.outcome, Some(JobOutcome::Killed), "{__m}");
    crate::kernel::jobs::drop_pending_wake(&handle.id);
}
#[tokio::test]
async fn promoted_foreground_is_background_for_stop_kill() {
    let own = owner("shell-promoted-stop");
    let _ = take_completed(Some(&own));
    let res = crate::tools::shell::run_blocking(
        "printf started; sleep 30",
        &std::env::temp_dir(),
        Some(own.clone()),
        150,
        None,
    )
    .await
    .expect("run_blocking");
    let id = match res {
        crate::tools::shell::BlockingResult::Background { handle, .. } => handle.id,
        _ => panic!("expected promotion"),
    };
    assert!(crate::tools::shell::kill_for_owner(&own, &id, false));
    let done = take_completed(Some(&own));
    assert_eq!(done.len(), 1, "promoted job keeps bash-result: {done:?}");
    assert_eq!(done[0].outcome, JobOutcome::Killed);
    crate::kernel::jobs::drop_pending_wake(&id);
}
