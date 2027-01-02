//! Per-call timeout_ms for the bash tool (OIR-180 Step 4 background).
use super::{TempDir, exec_err, exec_ok, job_id_of};
use crate::kernel::jobs::{JobOutcome, JobState};
use crate::kernel::mcp::tests::fixtures::pid_alive;
use serde_json::json;
use std::time::{Duration, Instant};
/// Poll until the job settles Cancelled/Timeout; returns nothing.
async fn wait_cancelled_timeout(id: &str, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let row = crate::kernel::jobs::get(id).expect("row");
        if row.state == JobState::Cancelled {
            assert_eq!(row.outcome, Some(JobOutcome::Timeout), "{what}");
            break;
        }
        assert!(Instant::now() < deadline, "{what} never settled: {row:?}");
        tokio::time::sleep(Duration::from_millis(15)).await;
    }
}
#[tokio::test]
async fn tools_bash_background_timeout_settles_cancelled_timeout() {
    let tmp = TempDir::new("bash-bg-timeout-ms");
    let mut ctx = tmp.ctx();
    ctx.session = Some(format!("bash-bg-timeout-ms-{}", std::process::id()));
    let started = Instant::now();
    let out = exec_ok(
        &ctx,
        "bash",
        json!({"command": "printf started; sleep 30", "background":
    true, "timeout_ms": 250}),
    )
    .await;
    let id = job_id_of(&out.content);
    wait_cancelled_timeout(&id, "background timeout").await;
    assert!(started.elapsed() < Duration::from_secs(5));
    let sid = ctx.session.as_deref().expect("session owner");
    let store = crate::kernel::store::Store::open(":memory:").expect("memory store");
    let status = crate::kernel::turn::job_status(&store, sid, &id, 50).expect("job_status ok");
    assert!(status.to_lowercase().contains("timeout"), "{status}");
    assert!(status.contains("cancelled"), "{status}");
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
    let out = exec_err(&ctx, "bash", json!({"command": command, "timeout_ms": 300})).await;
    let elapsed = started.elapsed();
    super::assert_contains_all(&out.content, &["started", "timeout after 300 ms"]);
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
    let __a = crate::tools::shell::take_completed(Some(&sid)).is_empty();
    assert!(__a, "no extra bash-result");
    let __a = crate::kernel::jobs::wake_state(&sid);
    assert_eq!(__a, crate::kernel::jobs::WakeCheck::Quiescent);
    #[cfg(unix)]
    {
        let __c1 = std::fs::read_to_string(&pidfile).expect("pid");
        let pid = __c1.trim().to_owned();
        assert!(!pid_alive(&pid), "process group {pid} survived timeout");
    }
}
#[tokio::test]
async fn tools_bash_promotes_then_job_timeout_kills_background() {
    let tmp = TempDir::new("bash-promote-timeout");
    let sid = format!("bash-promote-timeout-{}", std::process::id());
    let mut ctx = tmp.ctx();
    ctx.session = Some(sid.clone());
    ctx.bash_timeout_ms = Some(150);
    let out = exec_ok(
        &ctx,
        "bash",
        json!({"command": "printf started; sleep 30", "timeout_ms":
    600}),
    )
    .await;
    let __a = out
        .content
        .contains("Still running after 150 ms — moved to background");
    assert!(__a, "{}", out.content);
    let id = job_id_of(&out.content);
    wait_cancelled_timeout(&id, "promoted job").await;
    let done = crate::tools::shell::take_completed(Some(&sid));
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].outcome, JobOutcome::Timeout);
}
#[tokio::test]
async fn tools_bash_rejects_huge_timeout_ms() {
    let tmp = TempDir::new("bash-huge-timeout");
    let ctx = tmp.ctx();
    let out = exec_err(
        &ctx,
        "bash",
        json!({"command": "echo hi", "timeout_ms": u64::MAX}),
    )
    .await;
    assert!(out.content.contains("within bounds"), "{}", out.content);
}
