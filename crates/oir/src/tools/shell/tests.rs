use std::time::{Duration, Instant};

use serde_json::json;

use super::jobs::{has_running_notify, spawn_background, wait_completed};
use super::poll::window_snapshot;
use super::process::process;
use super::take_completed;
use super::{poll_limit_hit, record_tool_call, reset_poll_count};
use crate::tools::{ToolCtx, ToolOutput};

fn ctx() -> ToolCtx {
    ToolCtx {
        cwd: std::env::temp_dir(),
        ..ToolCtx::default()
    }
}

async fn status_of(id: &str) -> ToolOutput {
    process(&json!({"action": "status", "job_id": id}), &ctx()).await
}

async fn wait_status(id: &str, needle: &str) -> ToolOutput {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = status_of(id).await;
        if out.content.contains(needle) {
            return out;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {needle} in {}",
            out.content
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn shell_echo_completes_exit_0() {
    let handle =
        spawn_background("printf hello-bg\n", &std::env::temp_dir(), None, true).expect("spawn");
    let out = wait_status(&handle.id, "completed").await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("exit 0"), "{}", out.content);
    assert!(out.content.contains("hello-bg"), "{}", out.content);
    assert!(!out.content.contains("still running"), "{}", out.content);
}

#[tokio::test]
async fn shell_sleep_list_running_then_kill() {
    let handle = spawn_background(
        "printf started; sleep 30",
        &std::env::temp_dir(),
        None,
        true,
    )
    .expect("spawn");
    let list = process(&json!({"action": "list"}), &ctx()).await;
    assert!(!list.is_error, "{}", list.content);
    assert!(list.content.contains(&handle.id), "{}", list.content);
    assert!(list.content.contains("running"), "{}", list.content);
    let running = status_of(&handle.id).await;
    assert!(!running.is_error, "{}", running.content);
    assert!(
        running.content.ends_with(
            "[job still running — DO NOT POLL; end your turn and the completion arrives as a <bash-result job-id=\"…\"> message (with the last 50 lines / ≤6,000 chars of output)]"
        ),
        "{}",
        running.content
    );
    let killed = process(&json!({"action": "kill", "job_id": handle.id}), &ctx()).await;
    assert!(!killed.is_error, "{}", killed.content);
    assert_eq!(killed.content, format!("[job {} killed]", handle.id));
    let killed_status = wait_status(&handle.id, "killed").await;
    assert!(
        !killed_status.content.contains("still running"),
        "{}",
        killed_status.content
    );
}

#[tokio::test]
async fn shell_status_tail_lines_truncates() {
    let handle = spawn_background(
        "printf 'l1\nl2\nl3\nl4\nl5\n'",
        &std::env::temp_dir(),
        None,
        true,
    )
    .expect("spawn");
    wait_status(&handle.id, "completed").await;
    let out = process(
        &json!({"action": "status", "job_id": handle.id, "tail_lines": 2}),
        &ctx(),
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    let body: Vec<&str> = out.content.lines().skip(1).collect();
    let body = body.join("\n");
    assert!(body.contains("l4"), "{body}");
    assert!(body.contains("l5"), "{body}");
    assert!(!body.contains("l1"), "{body}");
}

#[tokio::test]
async fn shell_notify_false_is_silent_and_never_collected() {
    let owner = format!("shell-notify-false-{}", std::process::id());
    let handle = spawn_background(
        "printf done",
        &std::env::temp_dir(),
        Some(owner.clone()),
        false,
    )
    .expect("spawn");
    wait_status(&handle.id, "completed").await;
    assert!(
        !has_running_notify(&owner),
        "a notify=false job is never awaited"
    );
    assert!(
        take_completed(Some(&owner)).is_empty(),
        "a notify=false job never produces a bash-result"
    );
    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(1), wait_completed(&owner))
        .await
        .expect("wait_completed returns at once when no notify job runs");
    assert!(started.elapsed() < Duration::from_millis(500));
}

#[tokio::test]
async fn shell_wait_completed_wakes_on_notify_job() {
    let owner = format!("shell-wait-notify-{}", std::process::id());
    let started = Instant::now();
    let handle = spawn_background(
        "sleep 0.2; printf done",
        &std::env::temp_dir(),
        Some(owner.clone()),
        true,
    )
    .expect("spawn");
    assert!(has_running_notify(&owner), "notify job is running");
    tokio::time::timeout(Duration::from_secs(5), wait_completed(&owner))
        .await
        .expect("wait_completed wakes when the notify job finishes");
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(150), "elapsed {elapsed:?}");
    let done = take_completed(Some(&owner));
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].id, handle.id);
    assert_eq!(done[0].exit_code, Some(0));
    assert_eq!(done[0].status_label, "completed (exit 0)");
}

#[tokio::test]
async fn shell_unknown_job_errors() {
    let out = status_of("j999999999").await;
    assert!(out.is_error);
    assert!(out.content.contains("unknown job"), "{}", out.content);
    let kill = process(&json!({"action": "kill", "job_id": "j999999999"}), &ctx()).await;
    assert!(kill.is_error);
    assert!(kill.content.contains("unknown job"), "{}", kill.content);
}

fn session_ctx(session: &str) -> ToolCtx {
    ToolCtx {
        cwd: std::env::temp_dir(),
        session: Some(session.to_owned()),
        ..ToolCtx::default()
    }
}

#[test]
fn shell_poll_window_trips_on_three_consecutive_polls() {
    let sid = format!("shell-poll-window-{}", std::process::id());
    reset_poll_count(&sid);
    assert!(!poll_limit_hit(&sid));
    record_tool_call(&sid, true);
    record_tool_call(&sid, true);
    assert!(!poll_limit_hit(&sid));
    record_tool_call(&sid, true);
    assert!(poll_limit_hit(&sid));
    reset_poll_count(&sid);
    assert!(!poll_limit_hit(&sid));
}

#[test]
fn shell_poll_window_trips_on_a_run_anywhere_in_the_window() {
    let sid = format!("shell-poll-anyrun-{}", std::process::id());
    reset_poll_count(&sid);
    for _ in 0..3 {
        record_tool_call(&sid, true);
    }
    record_tool_call(&sid, false);
    record_tool_call(&sid, false);
    assert!(poll_limit_hit(&sid));
    for _ in 0..6 {
        record_tool_call(&sid, false);
    }
    assert!(!poll_limit_hit(&sid));
    reset_poll_count(&sid);
}

#[test]
fn shell_poll_window_requires_consecutive_polls() {
    let sid = format!("shell-poll-nonconsecutive-{}", std::process::id());
    reset_poll_count(&sid);
    record_tool_call(&sid, true);
    record_tool_call(&sid, true);
    record_tool_call(&sid, false);
    record_tool_call(&sid, true);
    record_tool_call(&sid, true);
    assert!(!poll_limit_hit(&sid));
    record_tool_call(&sid, true);
    assert!(poll_limit_hit(&sid));
    reset_poll_count(&sid);
}

#[test]
fn shell_poll_window_keeps_last_ten_calls() {
    let sid = format!("shell-poll-window10-{}", std::process::id());
    reset_poll_count(&sid);
    for _ in 0..3 {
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

#[tokio::test]
async fn shell_poll_limit_kill_does_not_count() {
    let sid = format!("shell-poll-kill-{}", std::process::id());
    reset_poll_count(&sid);
    let c = session_ctx(&sid);
    for _ in 0..5 {
        let out = process(&json!({"action": "kill", "job_id": "j999999999"}), &c).await;
        assert!(
            out.is_error && out.content.contains("unknown job"),
            "{}",
            out.content
        );
    }
    assert!(!poll_limit_hit(&sid));
    for _ in 0..2 {
        let out = process(&json!({"action": "list"}), &c).await;
        assert!(!out.is_error, "{}", out.content);
    }
    assert!(!poll_limit_hit(&sid));
    let third = process(&json!({"action": "list"}), &c).await;
    assert!(!third.is_error, "{}", third.content);
    assert!(poll_limit_hit(&sid));
    reset_poll_count(&sid);
}

#[tokio::test]
async fn shell_job_mirrored_into_kernel_jobs() {
    let handle = spawn_background(
        "printf mirror-bg\n",
        &std::env::temp_dir(),
        Some("owner-mirror-bash".to_owned()),
        true,
    )
    .expect("spawn");
    let out = wait_status(&handle.id, "completed").await;
    assert!(!out.is_error, "{}", out.content);
    let detail = crate::kernel::jobs::get(&handle.id).expect("mirrored bash row");
    assert_eq!(detail.kind, crate::kernel::jobs::JobKind::Bash);
    assert_eq!(detail.state, crate::kernel::jobs::JobState::Done);
    assert_eq!(detail.exit_code, Some(0));
    assert_eq!(detail.owner_sid, "owner-mirror-bash");
    assert!(detail.name.contains("printf mirror-bg"), "{}", detail.name);
}
