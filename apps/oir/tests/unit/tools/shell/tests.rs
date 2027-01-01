use super::jobs::spawn_background;
use super::process::process;
use super::tail::{has_running_notify, wait_completed};
use super::{poll_limit_hit, reset_poll_count, take_completed};
use crate::tools::{ToolCtx, ToolOutput};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
fn ctx() -> ToolCtx {
    ToolCtx {
        cwd: std::env::temp_dir(),
        ..ToolCtx::default()
    }
}
fn session_ctx(session: &str) -> ToolCtx {
    ToolCtx {
        cwd: std::env::temp_dir(),
        session: Some(session.to_owned()),
        ..ToolCtx::default()
    }
}
fn spawn(cmd: &str, owner: Option<String>, notify: bool) -> super::jobs::JobHandle {
    spawn_background(cmd, &std::env::temp_dir(), owner, notify).expect("spawn")
}
async fn proc(ctx: &ToolCtx, args: Value) -> ToolOutput {
    process(&args, ctx).await
}
async fn proc_ok(ctx: &ToolCtx, args: Value) -> ToolOutput {
    let out = proc(ctx, args).await;
    assert!(!out.is_error, "{}", out.content);
    out
}
async fn status_of(id: &str) -> ToolOutput {
    proc(&ctx(), json!({"action": "status", "job_id": id})).await
}
async fn wait_status(id: &str, needle: &str) -> ToolOutput {
    wait_status_as(id, needle, &ctx()).await
}
async fn wait_status_as(id: &str, needle: &str, ctx: &ToolCtx) -> ToolOutput {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let out = proc(ctx, json!({"action": "status", "job_id": id})).await;
        if out.content.contains(needle) {
            return out;
        }
        let __a = Instant::now() < deadline;
        assert!(__a, "timed out waiting for {needle} in {}", out.content);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
fn assert_contains_all(content: &str, needles: &[&str]) {
    for needle in needles {
        assert!(content.contains(needle), "missing {needle:?} in {content}");
    }
}
fn owner(tag: &str) -> String {
    format!("{tag}-{}", std::process::id())
}
#[tokio::test]
async fn shell_completed_spawn_cases() {
    // (case, command, needles in body, forbidden in body)
    let __t0 = &["exit 0", "hello-bg"];
    let __t1 = "echo-completes-exit-0";
    let cases: &[(&str, &str, &[&str], &[&str])] =
        &[(__t1, "printf hello-bg\n", __t0, &["still running"])];
    for (name, cmd, needles, forbidden) in cases {
        let handle = spawn(cmd, None, true);
        let out = wait_status(&handle.id, "completed").await;
        assert!(!out.is_error, "{name}: {}", out.content);
        assert_contains_all(&out.content, needles);
        for bad in *forbidden {
            let __a = !out.content.contains(bad);
            assert!(__a, "{name}: forbidden {bad:?} in {}", out.content);
        }
    }
    // The tail case with tail_lines=2 keeps only the last two lines.
    let handle = spawn("printf 'l1\nl2\nl3\nl4\nl5\n'", None, true);
    wait_status(&handle.id, "completed").await;
    let out = proc_ok(
        &ctx(),
        json!({"action": "status", "job_id": handle.id, "tail_lines": 2}),
    )
    .await;
    let body: Vec<&str> = out.content.lines().skip(1).collect();
    let body = body.join("\n");
    assert_contains_all(&body, &["l4", "l5"]);
    assert!(!body.contains("l1"), "{body}");
    // A completed job is mirrored into the kernel job table.
    let __a0 = "printf mirror-bg\n";
    let handle = spawn(__a0, Some("owner-mirror-bash".to_owned()), true);
    let out = wait_status_as(&handle.id, "completed", &session_ctx("owner-mirror-bash")).await;
    assert!(!out.is_error, "{}", out.content);
    let detail = crate::kernel::jobs::get(&handle.id).expect("mirrored bash row");
    assert_eq!(detail.kind, crate::kernel::jobs::JobKind::Bash);
    assert_eq!(detail.state, crate::kernel::jobs::JobState::Done);
    assert_eq!(detail.exit_code, Some(0));
    assert_eq!(detail.owner_sid, "owner-mirror-bash");
    assert!(detail.name.contains("printf mirror-bg"), "{}", detail.name);
}
#[tokio::test]
async fn shell_sleep_list_running_then_kill() {
    let c = ctx();
    let handle = spawn("printf started; sleep 30", None, true);
    let list = proc_ok(&c, json!({"action": "list"})).await;
    assert_contains_all(&list.content, &[&handle.id, "running"]);
    let running = status_of(&handle.id).await;
    assert!(
        running.content.ends_with(
            "[job still running — DO NOT POLL; end your turn and the completion arrives as a <bash-result job-id=\"…\"> message (with the last 50 lines / ≤6,000 chars of output)]"
        ),
        "{}",
        running.content
    );
    let killed = proc_ok(&c, json!({"action": "kill", "job_id": handle.id})).await;
    assert_eq!(killed.content, format!("[job {} killed]", handle.id));
    let killed_status = wait_status(&handle.id, "killed").await;
    let __a = !killed_status.content.contains("still running");
    assert!(__a, "{}", killed_status.content);
}
#[tokio::test]
async fn shell_notify_false_is_silent_and_never_collected() {
    let own = owner("shell-notify-false");
    let handle = spawn("printf done", Some(own.clone()), false);
    wait_status_as(&handle.id, "completed", &session_ctx(&own)).await;
    let __a = !has_running_notify(&own);
    assert!(__a, "a notify=false job is never awaited");
    let __a = take_completed(Some(&own)).is_empty();
    assert!(__a, "a notify=false job never produces a bash-result");
    let started = Instant::now();
    tokio::time::timeout(Duration::from_secs(1), wait_completed(&own))
        .await
        .expect("wait_completed returns at once when no notify job runs");
    assert!(started.elapsed() < Duration::from_millis(500));
}
#[tokio::test]
async fn shell_wait_completed_wakes_on_notify_job() {
    let own = owner("shell-wait-notify");
    let started = Instant::now();
    let handle = spawn("sleep 0.2; printf done", Some(own.clone()), true);
    assert!(has_running_notify(&own), "notify job is running");
    tokio::time::timeout(Duration::from_secs(5), wait_completed(&own))
        .await
        .expect("wait_completed wakes when the notify job finishes");
    let elapsed = started.elapsed();
    assert!(elapsed >= Duration::from_millis(150), "elapsed {elapsed:?}");
    let done = take_completed(Some(&own));
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].id, handle.id);
    assert_eq!(done[0].exit_code, Some(0));
    assert_eq!(done[0].status_label, "completed (exit 0)");
}
#[tokio::test]
async fn shell_poll_limit_kill_does_not_count() {
    let sid = owner("shell-poll-kill");
    reset_poll_count(&sid);
    let c = session_ctx(&sid);
    // Unknown job ids error for both status and kill.
    for args in [
        json!({"action": "status", "job_id": "j999999999"}),
        json!({"action": "kill", "job_id": "j999999999"}),
    ] {
        let out = proc(&c, args).await;
        assert!(out.is_error, "{}", out.content);
        assert!(out.content.contains("unknown job"), "{}", out.content);
    }
    for _ in 0..5 {
        let out = proc(&c, json!({"action": "kill", "job_id": "j999999999"})).await;
        let __a = out.is_error && out.content.contains("unknown job");
        assert!(__a, "{}", out.content);
    }
    assert!(!poll_limit_hit(&sid));
    for _ in 0..4 {
        proc_ok(&c, json!({"action": "list"})).await;
    }
    let __m = "4 polls pass (no running notify job: 5th also passes below)";
    assert!(!poll_limit_hit(&sid), "{__m}");
    let fifth = proc_ok(&c, json!({"action": "list"})).await;
    assert!(
        !fifth.is_error,
        "no trigger without a running notify job: {}",
        fifth.content
    );
    assert!(poll_limit_hit(&sid), "5th recorded poll hits in window");
    reset_poll_count(&sid);
}
#[tokio::test]
async fn shell_notify_completion_notes_pending_wake_until_taken() {
    use crate::kernel::jobs::{WakeCheck, wake_state};
    let own = owner("shell-wake");
    let _ = take_completed(Some(&own));
    let handle = spawn("printf wake-bash", Some(own.clone()), true);
    wait_status_as(&handle.id, "completed", &session_ctx(&own)).await;
    let mut state = wake_state(&own);
    for _ in 0..200 {
        if state == WakeCheck::PendingWake {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
        state = wake_state(&own);
    }
    let __m = "notify bash finish notes pending";
    assert_eq!(state, WakeCheck::PendingWake, "{__m}");
    let done = take_completed(Some(&own));
    assert_eq!(done.len(), 1);
    let __a = wake_state(&own);
    assert_eq!(__a, WakeCheck::Quiescent, "take clears pending");
    let owner2 = owner("shell-nowake");
    let h2 = spawn("printf no-wake", Some(owner2.clone()), false);
    wait_status_as(&h2.id, "completed", &session_ctx(&owner2)).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(wake_state(&owner2), WakeCheck::Quiescent);
}
