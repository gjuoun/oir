use std::time::{Duration, Instant};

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
    let handle = spawn_background("printf hello-bg\n", &std::env::temp_dir(), None).expect("spawn");
    let out = wait_status(&handle.id, "completed").await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.contains("exit 0"), "{}", out.content);
    assert!(out.content.contains("hello-bg"), "{}", out.content);
}

#[tokio::test]
async fn shell_sleep_list_running_then_kill() {
    let handle =
        spawn_background("printf started; sleep 30", &std::env::temp_dir(), None).expect("spawn");
    let list = process(&json!({"action": "list"}), &ctx()).await;
    assert!(!list.is_error, "{}", list.content);
    assert!(list.content.contains(&handle.id), "{}", list.content);
    assert!(list.content.contains("running"), "{}", list.content);
    let killed = process(&json!({"action": "kill", "job_id": handle.id}), &ctx()).await;
    assert!(!killed.is_error, "{}", killed.content);
    assert_eq!(killed.content, format!("[job {} killed]", handle.id));
    wait_status(&handle.id, "killed").await;
}

#[tokio::test]
async fn shell_status_tail_lines_truncates() {
    let handle = spawn_background("printf 'l1\nl2\nl3\nl4\nl5\n'", &std::env::temp_dir(), None)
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
async fn shell_unknown_job_errors() {
    let out = status_of("j999999999").await;
    assert!(out.is_error);
    assert!(out.content.contains("unknown job"), "{}", out.content);
    let kill = process(&json!({"action": "kill", "job_id": "j999999999"}), &ctx()).await;
    assert!(kill.is_error);
    assert!(kill.content.contains("unknown job"), "{}", kill.content);
}
