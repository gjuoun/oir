use std::thread;
use std::time::Instant;

use serde_json::json;

use super::jobs::spawn_background;
use super::process::process;
use crate::tools::{ToolCtx, ToolOutput};

fn ctx() -> ToolCtx {
    ToolCtx {
        cwd: std::env::temp_dir(),
        ..ToolCtx::default()
    }
}

fn wait_until(mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + std::time::Duration::from_secs(5);
    while Instant::now() < deadline {
        if check() {
            return;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(check(), "condition not met within 5s");
}

fn status_of(id: &str) -> ToolOutput {
    process(&json!({"action": "status", "job_id": id}), &ctx())
}

#[test]
fn shell_echo_completes_exit_0() {
    let handle = spawn_background("printf hello-bg\n", &std::env::temp_dir(), None).expect("spawn");
    wait_until(|| status_of(&handle.id).content.contains("completed"));
    let out = status_of(&handle.id);
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("exit 0"), "{}", out.content);
    assert!(out.content.contains("hello-bg"), "{}", out.content);
}

#[test]
fn shell_sleep_list_running_then_kill() {
    let handle =
        spawn_background("printf started; sleep 30", &std::env::temp_dir(), None).expect("spawn");
    let list = process(&json!({"action": "list"}), &ctx());
    assert!(!list.is_error, "{}", list.content);
    assert!(list.content.contains(&handle.id), "{}", list.content);
    assert!(list.content.contains("running"), "{}", list.content);
    let killed = process(&json!({"action": "kill", "job_id": handle.id}), &ctx());
    assert!(!killed.is_error, "{}", killed.content);
    assert_eq!(killed.content, format!("[job {} killed]", handle.id));
    wait_until(|| status_of(&handle.id).content.contains("killed"));
}

#[test]
fn shell_status_tail_lines_truncates() {
    let handle = spawn_background(
        "printf 'l1\\nl2\\nl3\\nl4\\nl5\\n'",
        &std::env::temp_dir(),
        None,
    )
    .expect("spawn");
    wait_until(|| status_of(&handle.id).content.contains("completed"));
    let out = process(
        &json!({"action": "status", "job_id": handle.id, "tail_lines": 2}),
        &ctx(),
    );
    assert!(!out.is_error, "{}", out.content);
    let body: Vec<&str> = out.content.lines().skip(1).collect();
    let body = body.join("\n");
    assert!(body.contains("l4"), "{body}");
    assert!(body.contains("l5"), "{body}");
    assert!(!body.contains("l1"), "{body}");
}

#[test]
fn shell_unknown_job_errors() {
    let out = status_of("j999999999");
    assert!(out.is_error);
    assert!(out.content.contains("unknown job"), "{}", out.content);
    let kill = process(&json!({"action": "kill", "job_id": "j999999999"}), &ctx());
    assert!(kill.is_error);
    assert!(kill.content.contains("unknown job"), "{}", kill.content);
}
