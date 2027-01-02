use super::super::files::blocking_timeout_ms;
use super::super::output::spill_if_needed;
use super::super::{MAX_OUTPUT, ToolCtx, ToolOutput};
use super::{
    TempDir, assert_contains_all, exec_err, exec_ok, job_id_of, kill_ok, poll_status, spilled_path,
};
use serde_json::json;
use std::path::PathBuf;
async fn spawn_bg(ctx: &ToolCtx, command: &str) -> String {
    let out = exec_ok(
        ctx,
        "bash",
        json!({"command": command, "background": true, "notify": false}),
    )
    .await;
    assert!(out.content.starts_with("[job "), "{}", out.content);
    assert!(out.content.contains(" pid "), "{}", out.content);
    job_id_of(&out.content)
}
#[tokio::test]
async fn tools_bash_exit_code_and_foreground_sleep_reject() {
    let tmp = TempDir::new("bash-exit");
    let mut ctx = tmp.ctx();
    ctx.session = Some(format!("bash-exit-{}", std::process::id()));
    let out = exec_err(
        &ctx,
        "bash",
        json!({"command": "printf out; printf err >&2; exit 7"}),
    )
    .await;
    assert_contains_all(&out.content, &["out", "err", "[exit code 7]"]);
    let ok = exec_ok(&ctx, "bash", json!({"command": "echo ok"})).await;
    assert_eq!(ok.content, "ok\n[exit code 0]");
    // Foreground sleep is rejected fast; a short sleep and a background sleep pass.
    let started = std::time::Instant::now();
    let out = exec_err(&ctx, "bash", json!({"command": "sleep 45; echo waited"})).await;
    let __a = out.content.contains("foreground sleep is not allowed");
    assert!(__a, "{}", out.content);
    assert!(started.elapsed() < std::time::Duration::from_secs(1));
    exec_ok(&ctx, "bash", json!({"command": "sleep 0.1; echo ok"})).await;
    let bg_id = spawn_bg(&ctx, "sleep 2").await;
    kill_ok(&ctx, &bg_id).await;
}
#[tokio::test]
async fn tools_bash_timeout_promotes_to_background() {
    let tmp = TempDir::new("bash-timeout");
    let mut ctx = tmp.ctx();
    ctx.session = Some(format!("bash-promote-{}", std::process::id()));
    ctx.bash_timeout_ms = Some(150);
    let started = std::time::Instant::now();
    let out = exec_ok(&ctx, "bash", json!({"command": "printf started; sleep 30"})).await;
    let elapsed = started.elapsed();
    assert!(out.content.starts_with("[job "), "{}", out.content);
    assert_contains_all(
        &out.content,
        &[
            " pid ",
            "Still running after 150 ms — moved to background",
            "DO NOT POLL",
        ],
    );
    let __a = elapsed < std::time::Duration::from_secs(2);
    assert!(__a, "elapsed {elapsed:?}");
    let id = job_id_of(&out.content);
    let status = poll_status(&ctx, &id, "started").await;
    assert!(status.contains("running"), "{status}");
    kill_ok(&ctx, &id).await;
    let after = poll_status(&ctx, &id, "cancelled").await;
    assert!(after.contains("cancelled"), "{after}");
}
#[test]
fn blocking_timeout_defaults_and_no_clamp() {
    assert_eq!(blocking_timeout_ms(&ToolCtx::default()), 30_000);
    for ms in [500_i64, 2_000_000_i64] {
        let seam = ToolCtx {
            bash_timeout_ms: Some(u32::try_from(ms).expect("fits")),
            ..Default::default()
        };
        assert_eq!(blocking_timeout_ms(&seam), ms, "{ms}");
    }
}
#[tokio::test]
async fn tools_bash_background_cases() {
    // A background job outlives the blocking timeout, then completes.
    let tmp = TempDir::new("bash-bg-timeout");
    let mut ctx = tmp.ctx();
    ctx.bash_timeout_ms = Some(100);
    ctx.session = Some(format!("bash-bg-cases-a-{}", std::process::id()));
    let started = std::time::Instant::now();
    let id = spawn_bg(&ctx, "printf bg; sleep 0.4; printf done").await;
    let __a = started.elapsed() < std::time::Duration::from_secs(2);
    assert!(__a, "background bash blocked: {:?}", started.elapsed());
    let finished = poll_status(&ctx, &id, "bash done").await;
    assert_contains_all(&finished, &["bg", "done", "exit_code 0"]);
    // job_list/job_status/job_kill over a long background job, then a done job.
    let tmp = TempDir::new("bash-bg");
    let mut ctx = tmp.ctx();
    ctx.session = Some(format!("bash-bg-cases-b-{}", std::process::id()));
    let started = std::time::Instant::now();
    let id = spawn_bg(&ctx, "printf started; sleep 30").await;
    let __a = started.elapsed() < std::time::Duration::from_secs(2);
    assert!(__a, "background bash blocked: {:?}", started.elapsed());
    let sid = ctx.session.as_deref().expect("session owner");
    let list = crate::kernel::turn::job_list(sid).expect("job_list ok");
    assert!(list.contains(&id), "{list}");
    assert!(list.contains(&format!("{id}\tbash\trunning\t")), "{list}");
    let status = poll_status(&ctx, &id, "started").await;
    assert!(status.contains(&id), "{status}");
    kill_ok(&ctx, &id).await;
    let after = poll_status(&ctx, &id, "cancelled").await;
    assert!(after.contains("cancelled"), "{after}");
    let done_id = spawn_bg(&ctx, "printf done; exit 3").await;
    let finished = poll_status(&ctx, &done_id, "bash done").await;
    assert_contains_all(&finished, &["exit_code 3", "done"]);
}
#[tokio::test]
async fn tools_bash_spill_readable_and_threshold() {
    let tmp = TempDir::new("bash-spill");
    let ctx = tmp.ctx();
    let command = "awk 'BEGIN { for (i = 1; i <= 16000; i++) printf \"row %05d %040d\\n\", i, i }'";
    let out = exec_ok(&ctx, "bash", json!({"command": command})).await;
    assert!(out.content.len() < MAX_OUTPUT, "len {}", out.content.len());
    assert!(out.content.contains("[… "), "{}", out.content);
    let saved: PathBuf = spilled_path(&out.content);
    assert!(saved.exists(), "missing spill file {}", saved.display());
    let next = exec_ok(
        &ctx,
        "read",
        json!({"path": saved.to_string_lossy().into_owned(),
    "start_line": 15995, "end_line": 16004}),
    )
    .await;
    assert_contains_all(&next.content, &["row 15995", "row 16000", "[exit code 0]"]);
    let _ = std::fs::remove_file(&saved);
    let custom = ToolCtx {
        cwd: tmp.path().to_path_buf(),
        data_dir: Some(tmp.path().join("data")),
        session: Some("sess-1".to_string()),
        bash_timeout_ms: None,
    };
    let direct = spill_if_needed("bash", ToolOutput::ok("x".repeat(MAX_OUTPUT + 1)), &custom);
    let custom_path = spilled_path(&direct.content);
    let __a = custom_path.starts_with(tmp.path().join("data/tool-output/sess-1"));
    assert!(__a, "{}", custom_path.display());
    let _ = std::fs::remove_file(&custom_path);
    // Threshold boundary: at the limit no spill, over it spills.
    let at_limit = spill_if_needed("bash", ToolOutput::ok("x".repeat(MAX_OUTPUT)), &ctx);
    assert_eq!(at_limit.content.len(), MAX_OUTPUT);
    assert!(!at_limit.content.contains("The full output is saved at"));
    let over = spill_if_needed("bash", ToolOutput::ok("x".repeat(MAX_OUTPUT + 1)), &ctx);
    assert!(over.content.contains("The full output is saved at"));
    let _ = std::fs::remove_file(spilled_path(&over.content));
}
