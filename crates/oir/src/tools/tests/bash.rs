use std::path::PathBuf;

use serde_json::json;

use super::super::files::blocking_timeout_ms;
use super::super::output::spill_if_needed;
use super::super::{MAX_OUTPUT, ToolCtx, ToolOutput, execute};
use super::TempDir;

fn job_id_of(content: &str) -> String {
    let start = content.find("[job ").expect("job handle") + 5;
    let rest = &content[start..];
    rest[..rest.find(' ').expect("job id terminator")].to_string()
}

async fn poll_status(ctx: &ToolCtx, id: &str, needle: &str) -> String {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        let out = execute("process", &json!({"action": "status", "job_id": id}), ctx).await;
        if out.content.contains(needle) {
            return out.content;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "timed out waiting for {needle:?} in {}",
            out.content
        );
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn tools_bash_exit_code() {
    let tmp = TempDir::new("bash-exit");
    let ctx = tmp.ctx();
    let out = execute(
        "bash",
        &json!({"command": "printf out; printf err >&2; exit 7"}),
        &ctx,
    )
    .await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("out"), "{}", out.content);
    assert!(out.content.contains("err"), "{}", out.content);
    assert!(out.content.contains("[exit code 7]"), "{}", out.content);

    let ok = execute("bash", &json!({"command": "echo ok"}), &ctx).await;
    assert!(!ok.is_error, "{}", ok.content);
    assert_eq!(ok.content, "ok\n[exit code 0]");
}

#[tokio::test]
async fn tools_bash_timeout() {
    let tmp = TempDir::new("bash-timeout");
    let mut ctx = tmp.ctx();
    ctx.bash_timeout_ms = Some(150);
    let started = std::time::Instant::now();
    let out = execute(
        "bash",
        &json!({"command": "printf started; sleep 30"}),
        &ctx,
    )
    .await;
    let elapsed = started.elapsed();
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.starts_with("[job "), "{}", out.content);
    assert!(out.content.contains(" pid "), "{}", out.content);
    assert!(
        out.content
            .contains("Still running after 150 ms — moved to background"),
        "{}",
        out.content
    );
    assert!(out.content.contains("DO NOT POLL"), "{}", out.content);
    assert!(
        elapsed < std::time::Duration::from_secs(2),
        "elapsed {elapsed:?}"
    );
    let id = job_id_of(&out.content);
    let status = poll_status(&ctx, &id, "started").await;
    assert!(status.contains("running"), "{status}");
    let killed = execute("process", &json!({"action": "kill", "job_id": id}), &ctx).await;
    assert!(!killed.is_error, "{}", killed.content);
    assert_eq!(killed.content, format!("[job {id} killed]"));
    let after = poll_status(&ctx, &id, "killed").await;
    assert!(after.contains("killed"), "{after}");
}

#[tokio::test]
async fn tools_bash_ignores_call_timeout_ms() {
    let tmp = TempDir::new("bash-ctx-timeout");
    let mut ctx = tmp.ctx();
    ctx.bash_timeout_ms = Some(150);
    for input in [
        json!({"command": "printf started; sleep 30"}),
        json!({"command": "printf started; sleep 30", "timeout_ms": 400}),
    ] {
        let started = std::time::Instant::now();
        let out = execute("bash", &input, &ctx).await;
        let elapsed = started.elapsed();
        assert!(!out.is_error, "{}", out.content);
        assert!(
            out.content
                .contains("Still running after 150 ms — moved to background"),
            "{}",
            out.content
        );
        assert!(out.content.contains("DO NOT POLL"), "{}", out.content);
        assert!(
            elapsed < std::time::Duration::from_secs(2),
            "elapsed {elapsed:?}"
        );
        let id = job_id_of(&out.content);
        let killed = execute("process", &json!({"action": "kill", "job_id": id}), &ctx).await;
        assert!(!killed.is_error, "{}", killed.content);
        let after = poll_status(&ctx, &id, "killed").await;
        assert!(after.contains("killed"), "{after}");
    }
}

#[tokio::test]
async fn tools_bash_rejects_foreground_sleep() {
    let tmp = TempDir::new("bash-sleep");
    let ctx = tmp.ctx();
    let started = std::time::Instant::now();
    let out = execute("bash", &json!({"command": "sleep 45; echo waited"}), &ctx).await;
    assert!(out.is_error, "{}", out.content);
    assert!(
        out.content.contains("foreground sleep is not allowed"),
        "{}",
        out.content
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    let short = execute("bash", &json!({"command": "sleep 0.1; echo ok"}), &ctx).await;
    assert!(!short.is_error, "{}", short.content);
    let bg = execute(
        "bash",
        &json!({"command": "sleep 2", "background": true}),
        &ctx,
    )
    .await;
    assert!(!bg.is_error, "{}", bg.content);
    let id = job_id_of(&bg.content);
    let _ = execute("process", &json!({"action": "kill", "job_id": id}), &ctx).await;
}

#[test]
fn blocking_timeout_default_is_30s() {
    assert_eq!(blocking_timeout_ms(&ToolCtx::default()), 30_000);
}

#[test]
fn blocking_timeout_has_no_clamp() {
    let seam = ToolCtx {
        bash_timeout_ms: Some(500),
        ..Default::default()
    };
    assert_eq!(blocking_timeout_ms(&seam), 500);
    assert_eq!(blocking_timeout_ms(&ToolCtx::default()), 30_000);
    let huge = ToolCtx {
        bash_timeout_ms: Some(2_000_000),
        ..Default::default()
    };
    assert_eq!(blocking_timeout_ms(&huge), 2_000_000);
}

#[tokio::test]
async fn tools_bash_background_outlives_blocking_timeout() {
    let tmp = TempDir::new("bash-bg-timeout");
    let mut ctx = tmp.ctx();
    ctx.bash_timeout_ms = Some(100);
    let started = std::time::Instant::now();
    let out = execute(
        "bash",
        &json!({"command": "printf bg; sleep 0.4; printf done", "background": true}),
        &ctx,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "background bash blocked: {:?}",
        started.elapsed()
    );
    assert!(out.content.starts_with("[job "), "{}", out.content);
    assert!(out.content.contains(" pid "), "{}", out.content);
    let id = job_id_of(&out.content);
    let finished = poll_status(&ctx, &id, "completed").await;
    assert!(finished.contains("bg"), "{finished}");
    assert!(finished.contains("done"), "{finished}");
}

#[tokio::test]
async fn tools_bash_background_and_process() {
    let tmp = TempDir::new("bash-bg");
    let ctx = tmp.ctx();

    let started = std::time::Instant::now();
    let out = execute(
        "bash",
        &json!({"command": "printf started; sleep 30", "background": true}),
        &ctx,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "background bash blocked: {:?}",
        started.elapsed()
    );
    assert!(out.content.starts_with("[job "), "{}", out.content);
    assert!(out.content.contains(" pid "), "{}", out.content);
    let id = job_id_of(&out.content);

    let list = execute("process", &json!({"action": "list"}), &ctx).await;
    assert!(!list.is_error, "{}", list.content);
    assert!(list.content.contains(&id), "{}", list.content);

    let status = poll_status(&ctx, &id, "started").await;
    assert!(status.contains(&id), "{status}");

    let killed = execute("process", &json!({"action": "kill", "job_id": id}), &ctx).await;
    assert!(!killed.is_error, "{}", killed.content);
    assert_eq!(killed.content, format!("[job {id} killed]"));
    let after = poll_status(&ctx, &id, "killed").await;
    assert!(after.contains("killed"), "{after}");

    let done = execute(
        "bash",
        &json!({"command": "printf done; exit 3", "background": true}),
        &ctx,
    )
    .await;
    assert!(!done.is_error, "{}", done.content);
    let done_id = job_id_of(&done.content);
    let finished = poll_status(&ctx, &done_id, "completed").await;
    assert!(finished.contains("exit 3"), "{finished}");
    assert!(finished.contains("done"), "{finished}");
}

#[tokio::test]
async fn tools_bash_spill_readable() {
    let tmp = TempDir::new("bash-spill");
    let ctx = tmp.ctx();
    let command = "awk 'BEGIN { for (i = 1; i <= 16000; i++) printf \"row %05d %040d\\n\", i, i }'";
    let out = execute("bash", &json!({"command": command}), &ctx).await;
    assert!(!out.is_error, "{}", out.content);
    assert!(out.content.len() < MAX_OUTPUT, "len {}", out.content.len());
    assert!(out.content.contains("[… "), "{}", out.content);

    let marker = "The full output is saved at ";
    let start = out.content.find(marker).expect("spill note") + marker.len();
    let rest = &out.content[start..];
    let end = rest.find(';').expect("path terminator");
    let saved = PathBuf::from(&rest[..end]);
    assert!(saved.exists(), "missing spill file {}", saved.display());

    let saved_str = saved.to_string_lossy().into_owned();
    let next = execute(
        "read",
        &json!({"path": saved_str, "start_line": 15995, "end_line": 16004}),
        &ctx,
    )
    .await;
    assert!(!next.is_error, "{}", next.content);
    assert!(next.content.contains("row 15995"), "{}", next.content);
    assert!(next.content.contains("row 16000"), "{}", next.content);
    assert!(next.content.contains("[exit code 0]"), "{}", next.content);
    let _ = std::fs::remove_file(&saved);

    let custom = ToolCtx {
        cwd: tmp.path().to_path_buf(),
        data_dir: Some(tmp.path().join("data")),
        session: Some("sess-1".to_string()),
        bash_timeout_ms: None,
    };
    let direct = spill_if_needed("bash", ToolOutput::ok("x".repeat(MAX_OUTPUT + 1)), &custom);
    let start = direct.content.find(marker).expect("custom spill note") + marker.len();
    let rest = &direct.content[start..];
    let end = rest.find(';').expect("custom path terminator");
    let custom_path = PathBuf::from(&rest[..end]);
    assert!(
        custom_path.starts_with(tmp.path().join("data/tool-output/sess-1")),
        "{}",
        custom_path.display()
    );
    let _ = std::fs::remove_file(&custom_path);
}

#[test]
fn tools_spill_threshold_is_max_output() {
    let tmp = TempDir::new("spill-boundary");
    let ctx = tmp.ctx();
    let at_limit = spill_if_needed("bash", ToolOutput::ok("x".repeat(MAX_OUTPUT)), &ctx);
    assert_eq!(at_limit.content.len(), MAX_OUTPUT);
    assert!(!at_limit.content.contains("The full output is saved at"));
    let over = spill_if_needed("bash", ToolOutput::ok("x".repeat(MAX_OUTPUT + 1)), &ctx);
    assert!(over.content.contains("The full output is saved at"));
}
