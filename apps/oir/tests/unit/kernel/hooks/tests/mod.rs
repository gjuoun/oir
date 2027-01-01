use super::*;
use crate::kernel::mcp::tests::fixtures::TempDir;
use serde_json::{Value, json};
use std::path::Path;
use std::time::{Duration, Instant};
use tokio_util::sync::CancellationToken;
fn spec(event: HookEvent, command: String) -> HookSpec {
    crate::kernel::mcp::tests::fixtures::hook_spec(event, command)
}
fn ctx<'a>(dir: &'a Path, cancel: &'a CancellationToken) -> HookCtx<'a> {
    HookCtx {
        cwd: dir,
        session_id: "sid-test",
        cancel,
    }
}
async fn go(
    dir: &Path,
    specs: &[HookSpec],
    event: HookEvent,
    payload: &Value,
    name: &str,
) -> HookOutcome {
    let cancel = CancellationToken::new();
    let c = ctx(dir, &cancel);
    run_hooks(specs, event, payload, name, &c).await
}
mod matcher;
mod run;
