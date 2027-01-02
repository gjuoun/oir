use super::jobs::spawn_background;
use super::tail::{has_running_notify, wait_completed};
use super::{poll_limit_hit, reset_poll_count, take_completed};
use crate::kernel::store::Store;
use crate::tools::ToolOutput;
use std::time::{Duration, Instant};

fn memory_store() -> Store {
    Store::open(":memory:").expect("memory store")
}
fn tool_out(res: Result<String, String>) -> ToolOutput {
    match res {
        Ok(content) => ToolOutput::ok(content),
        Err(err) => ToolOutput::err(err),
    }
}
fn status_call(store: &Store, sid: &str, id: &str, tail_lines: usize) -> ToolOutput {
    tool_out(crate::kernel::turn::job_status(store, sid, id, tail_lines))
}
fn list_call(sid: &str) -> ToolOutput {
    tool_out(crate::kernel::turn::job_list(sid))
}
async fn kill_call(store: &mut Store, sid: &str, id: &str) -> ToolOutput {
    tool_out(crate::kernel::turn::job_kill(store, sid, id).await)
}
async fn wait_header_state(store: &Store, sid: &str, id: &str, state: &str) -> ToolOutput {
    let deadline = Instant::now() + Duration::from_secs(5);
    let want = format!(" bash {state} ");
    loop {
        let out = status_call(store, sid, id, 50);
        if !out.is_error
            && out
                .content
                .lines()
                .next()
                .is_some_and(|h| h.contains(&want))
        {
            return out;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for state {state:?} of {id} in {}",
            out.content
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
fn spawn(cmd: &str, owner: Option<String>, notify: bool) -> super::jobs::JobHandle {
    spawn_background(cmd, &std::env::temp_dir(), owner, notify).expect("spawn")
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
    let store = memory_store();
    let own = owner("shell-completed");
    // (case, command, needles in job_status, forbidden in job_status)
    let cases: &[(&str, &str, &[&str], &[&str])] = &[(
        "echo-completes-exit-0",
        "printf hello-bg\n",
        &["exit_code 0", "hello-bg"],
        &["still running", "do not poll"],
    )];
    for (name, cmd, needles, forbidden) in cases {
        let handle = spawn(cmd, Some(own.clone()), false);
        let out = wait_header_state(&store, &own, &handle.id, "done").await;
        assert!(!out.is_error, "{name}: {}", out.content);
        assert_contains_all(&out.content, needles);
        for bad in *forbidden {
            assert!(
                !out.content.contains(bad),
                "{name}: forbidden {bad:?} in {}",
                out.content
            );
        }
    }
    // The tail case with tail_lines=2 keeps only the last two output lines.
    let tail_handle = spawn("printf 'l1\nl2\nl3\nl4\nl5\n'", Some(own.clone()), false);
    let done = wait_header_state(&store, &own, &tail_handle.id, "done").await;
    assert!(!done.is_error, "{}", done.content);
    let out = status_call(&store, &own, &tail_handle.id, 2);
    assert!(!out.is_error, "{}", out.content);
    let all: Vec<&str> = out.content.lines().collect();
    let n = all.len();
    assert!(n >= 4, "too few lines: {all:?}");
    assert_eq!(
        &all[n - 2..],
        ["l4", "l5"],
        "tail_lines=2 must cut tail to l4/l5: {all:?}"
    );
    assert!(
        all[n - 3].starts_with("name "),
        "no leftover l1-l3 between name and tail: {all:?}"
    );
    // A done job is mirrored into the kernel job table with Done / exit_code 0.
    let mirror_owner = owner("owner-mirror-bash");
    let handle = spawn("printf mirror-bg\n", Some(mirror_owner.clone()), true);
    let out = wait_header_state(&store, &mirror_owner, &handle.id, "done").await;
    assert!(!out.is_error, "{}", out.content);
    let detail = crate::kernel::jobs::get(&handle.id).expect("mirrored bash row");
    assert_eq!(detail.kind, crate::kernel::jobs::JobKind::Bash);
    assert_eq!(detail.state, crate::kernel::jobs::JobState::Done);
    assert_eq!(detail.exit_code, Some(0));
    assert_eq!(detail.owner_sid, mirror_owner);
    assert!(detail.name.contains("printf mirror-bg"), "{}", detail.name);
}
#[tokio::test]
async fn shell_sleep_list_running_then_kill() {
    let sid = owner("shell-sleep-list");
    let store = memory_store();
    let mut kill_store = memory_store();
    let handle = spawn("printf started; sleep 30", Some(sid.clone()), true);
    let list = list_call(&sid);
    assert!(!list.is_error, "{}", list.content);
    assert!(
        list.content
            .contains(&format!("{}\tbash\trunning\t", handle.id)),
        "{}",
        list.content
    );
    let running = status_call(&store, &sid, &handle.id, 50);
    assert!(!running.is_error, "{}", running.content);
    assert!(
        running.content.ends_with(
            "[still running — do not poll; end your turn and the completion arrives as a result message]"
        ),
        "{}",
        running.content
    );
    let killed = kill_call(&mut kill_store, &sid, &handle.id).await;
    assert!(!killed.is_error, "{}", killed.content);
    assert_eq!(killed.content, format!("[job {} killed]", handle.id));
    let killed_status = wait_header_state(&store, &sid, &handle.id, "cancelled").await;
    assert!(
        !killed_status.content.contains("still running"),
        "{}",
        killed_status.content
    );
    assert!(
        !killed_status.content.contains("do not poll"),
        "{}",
        killed_status.content
    );
}
#[tokio::test]
async fn shell_notify_false_is_silent_and_never_collected() {
    let store = memory_store();
    let own = owner("shell-notify-false");
    let handle = spawn("printf done", Some(own.clone()), false);
    let done = wait_header_state(&store, &own, &handle.id, "done").await;
    assert!(!done.is_error, "{}", done.content);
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
    let store = memory_store();
    let mut kill_store = memory_store();
    // Unknown job ids error for both status and kill.
    for out in [
        status_call(&store, &sid, "j999999999", 50),
        kill_call(&mut kill_store, &sid, "j999999999").await,
    ] {
        assert!(out.is_error, "{}", out.content);
        assert!(out.content.contains("unknown job"), "{}", out.content);
    }
    for _ in 0..5 {
        let out = kill_call(&mut kill_store, &sid, "j999999999").await;
        assert!(
            out.is_error && out.content.contains("unknown job"),
            "{}",
            out.content
        );
    }
    assert!(!poll_limit_hit(&sid));
    for _ in 0..4 {
        let out = list_call(&sid);
        assert!(!out.is_error, "{}", out.content);
        assert_eq!(out.content, "[no jobs]");
    }
    let __m = "4 polls pass (no running notify job: 5th also passes below)";
    assert!(!poll_limit_hit(&sid), "{__m}");
    let fifth = list_call(&sid);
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
    let store = memory_store();
    let own = owner("shell-wake");
    let _ = take_completed(Some(&own));
    let handle = spawn("printf wake-bash", Some(own.clone()), true);
    let done = wait_header_state(&store, &own, &handle.id, "done").await;
    assert!(!done.is_error, "{}", done.content);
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
    let done2 = wait_header_state(&store, &owner2, &h2.id, "done").await;
    assert!(!done2.is_error, "{}", done2.content);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(wake_state(&owner2), WakeCheck::Quiescent);
}
