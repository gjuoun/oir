//! Shared job/peer helpers for the peer test modules.
use super::{job_id_of, peer_ctx, peer_template};
use crate::kernel::peer::call_tool;
use crate::kernel::peer::job_ops::PeerCtx;
use crate::kernel::peer::template::PeerTemplate;
use crate::kernel::store::Store;
pub(super) fn job_template(record: &std::path::Path, extra: &[(&str, &str)]) -> PeerTemplate {
    peer_template(record, None, Some("gemini-helium-low"), None, None, extra)
}
pub(super) fn mode_template(
    record: &std::path::Path,
    mode: &str,
    extra: &[(&str, &str)],
) -> PeerTemplate {
    peer_template(record, Some(mode), None, None, None, extra)
}
pub(super) fn ctx_for(
    store: Store,
    parent: &str,
    record: &std::path::Path,
    max_parallel: u32,
    extra: &[(&str, &str)],
) -> PeerCtx {
    peer_ctx(store, parent, job_template(record, extra), max_parallel)
}
pub(super) fn ack_job(ack: &str) -> String {
    job_id_of(ack).expect("ack job id")
}
/// Issue a peer_prompt call_tool.
pub(super) async fn prompt(ctx: &PeerCtx, input: serde_json::Value) -> Result<String, String> {
    call_tool(ctx, "peer_prompt", &input).await
}
/// Wait until a registry job is no longer running.
pub(super) async fn wait_idle(job_id: &str) {
    for _ in 0..1000 {
        let idle = crate::kernel::peer::job::lock_registry()
            .jobs
            .get(job_id)
            .is_none_or(|e| !e.running);
        if idle {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("job {job_id} did not settle");
}
/// Wait until the fake ACP record shows `n` prompts.
pub(super) async fn wait_prompt_count(record: &std::path::Path, n: usize) {
    for _ in 0..1000 {
        let text = std::fs::read_to_string(record).unwrap_or_default();
        if text.lines().filter(|l| l.contains("prompt_texts")).count() >= n {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!("fixture never recorded {n} prompt(s)");
}
/// Drop a registry job entry and kill its child session.
pub(super) fn remove_job(job_id: &str) {
    let entry = crate::kernel::peer::job::lock_registry()
        .jobs
        .remove(job_id);
    if let Some(entry) = entry
        && let Some(session) = &entry.session
    {
        session.kill_child();
    }
}
/// Poll the completion injector until it delivers or gives up.
pub(super) async fn wait_injected(store: &Store, parent: &str) -> bool {
    for _ in 0..300 {
        if crate::kernel::peer::inject_completed_peer(store, parent).unwrap_or(false) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    false
}
pub(super) fn read_record(path: &std::path::Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}
/// Prompt a standard agy task and return the ack.
pub(super) async fn prompt_ok(ctx: &PeerCtx, task: &str) -> String {
    prompt(ctx, serde_json::json!({ "task": task, "peer": "agy" }))
        .await
        .expect("prompt")
}
/// PeerCtx with the fake-ACP delay env set.
pub(super) fn ctx_delay(
    store: Store,
    parent: &str,
    record: &std::path::Path,
    delay_ms: &str,
) -> PeerCtx {
    ctx_for(store, parent, record, 4, &[("FAKE_ACP_DELAY_MS", delay_ms)])
}
/// PeerCtx with fake-ACP mode and delay env set.
pub(super) fn ctx_mode_delay(
    store: Store,
    parent: &str,
    record: &std::path::Path,
    mode: &str,
    delay_ms: &str,
) -> PeerCtx {
    ctx_for(
        store,
        parent,
        record,
        4,
        &[("FAKE_ACP_MODE", mode), ("FAKE_ACP_DELAY_MS", delay_ms)],
    )
}
