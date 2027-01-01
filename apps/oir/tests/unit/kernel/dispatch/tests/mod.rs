use super::*;
use std::path::Path;
mod hooks;
mod images;
#[cfg(feature = "tls")]
mod mcp;
mod tool_use;
use crate::kernel::mcp::tests::fixtures::TempDir;
fn tool_ctx(cwd: &Path) -> ToolCtx {
    ToolCtx {
        cwd: cwd.to_path_buf(),
        data_dir: None,
        session: None,
        bash_timeout_ms: None,
    }
}
async fn exec(dir: &Path, id: &str, name: &str, input: &Value) -> ToolResultPayload {
    exec_specs(dir, id, name, input, &[]).await
}
async fn exec_specs(
    dir: &Path,
    id: &str,
    name: &str,
    input: &Value,
    specs: &[HookSpec],
) -> ToolResultPayload {
    let ctx = tool_ctx(dir);
    execute_tool_use(id, name, input, &ctx, specs, &CancellationToken::new()).await
}
async fn exec_mcp(
    id: &str,
    name: &str,
    input: &Value,
    sup: Option<&Arc<Supervisor>>,
    ctx: &ToolCtx,
) -> ToolResultPayload {
    execute_mcp_tool_use(id, name, input, sup, ctx).await
}
use crate::kernel::mcp::tests::fixtures::hook_script;
fn hook(event: HookEvent, command: String) -> HookSpec {
    crate::kernel::mcp::tests::fixtures::hook_spec(event, command)
}
fn hook_with(event: HookEvent, command: String, matcher: &str) -> HookSpec {
    let mut spec = hook(event, command);
    spec.matcher = matcher.to_owned();
    spec
}
