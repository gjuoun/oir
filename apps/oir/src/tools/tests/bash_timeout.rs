//! Per-call timeout_ms for the bash tool (OIR-180 Step 4 background).

use std::time::{Duration, Instant};

use serde_json::json;

use super::{TempDir, execute};
use crate::kernel::jobs::{JobOutcome, JobState};

fn job_id_of(content: &str) -> String {
    let start = content.find("[job ").expect("job handle") + 5;
    let rest = &content[start..];
    rest[..rest.find(' ').expect("job id terminator")].to_string()
}

#[tokio::test]
async fn tools_bash_background_timeout_settles_cancelled_timeout() {
    let tmp = TempDir::new("bash-bg-timeout-ms");
    let ctx = tmp.ctx();
    let started = Instant::now();
    let out = execute(
        "bash",
        &json!({"command": "printf started; sleep 30", "background": true, "timeout_ms": 250}),
        &ctx,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    let id = job_id_of(&out.content);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let row = crate::kernel::jobs::get(&id).expect("row");
        if row.state == JobState::Cancelled {
            assert_eq!(row.outcome, Some(JobOutcome::Timeout));
            break;
        }
        assert!(Instant::now() < deadline, "row never settled: {row:?}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    assert!(started.elapsed() < Duration::from_secs(5));
    let status = execute("process", &json!({"action": "status", "job_id": id}), &ctx).await;
    assert!(status.content.contains("timeout"), "{}", status.content);
}

#[tokio::test]
async fn tools_bash_call_timeout_ms_kills_foreground() {
    let tmp = TempDir::new("bash-fg-timeout");
    let sid = format!("bash-fg-timeout-{}", std::process::id());
    let mut ctx = tmp.ctx();
    ctx.session = Some(sid.clone());
    let pidfile = tmp.path().join("pid");
    let command = format!("echo $$ > {}; printf started; sleep 30", pidfile.display());
    let started = Instant::now();
    let out = execute(
        "bash",
        &json!({"command": command, "timeout_ms": 300}),
        &ctx,
    )
    .await;
    let elapsed = started.elapsed();
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("started"), "{}", out.content);
    assert!(
        out.content.contains("timeout after 300 ms"),
        "{}",
        out.content
    );
    assert!(elapsed < Duration::from_secs(3), "elapsed {elapsed:?}");
    assert!(elapsed >= Duration::from_millis(200), "early: {elapsed:?}");
    let rows = crate::kernel::jobs::list_for_owner(&sid);
    let row = rows
        .iter()
        .rev()
        .find(|r| r.kind == crate::kernel::jobs::JobKind::Bash)
        .expect("row");
    let detail = crate::kernel::jobs::get(&row.id).expect("detail");
    assert_eq!(detail.state, JobState::Cancelled);
    assert_eq!(detail.outcome, Some(JobOutcome::Timeout));
    assert!(
        crate::tools::shell::take_completed(Some(&sid)).is_empty(),
        "no extra bash-result"
    );
    assert_eq!(
        crate::kernel::jobs::wake_state(&sid),
        crate::kernel::jobs::WakeCheck::Quiescent
    );
    #[cfg(unix)]
    {
        let pid = std::fs::read_to_string(&pidfile)
            .expect("pid")
            .trim()
            .to_owned();
        let alive = std::process::Command::new("kill")
            .args(["-0", "--", &format!("-{pid}")])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        assert!(!alive, "process group {pid} survived timeout");
    }
}

#[tokio::test]
async fn tools_bash_promotes_then_job_timeout_kills_background() {
    let tmp = TempDir::new("bash-promote-timeout");
    let sid = format!("bash-promote-timeout-{}", std::process::id());
    let mut ctx = tmp.ctx();
    ctx.session = Some(sid.clone());
    ctx.bash_timeout_ms = Some(150);
    let out = execute(
        "bash",
        &json!({"command": "printf started; sleep 30", "timeout_ms": 600}),
        &ctx,
    )
    .await;
    assert!(!out.is_error, "{}", out.content);
    assert!(
        out.content
            .contains("Still running after 150 ms — moved to background"),
        "{}",
        out.content
    );
    let id = job_id_of(&out.content);
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let row = crate::kernel::jobs::get(&id).expect("row");
        if row.state == JobState::Cancelled {
            assert_eq!(row.outcome, Some(JobOutcome::Timeout));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "promoted job never timed out: {row:?}"
        );
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
    let done = crate::tools::shell::take_completed(Some(&sid));
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].outcome, JobOutcome::Timeout);
}

#[tokio::test]
async fn tools_bash_rejects_huge_timeout_ms() {
    let tmp = TempDir::new("bash-huge-timeout");
    let ctx = tmp.ctx();
    let out = execute(
        "bash",
        &json!({"command": "echo hi", "timeout_ms": u64::MAX}),
        &ctx,
    )
    .await;
    assert!(out.is_error, "{}", out.content);
    assert!(out.content.contains("within bounds"), "{}", out.content);
}
