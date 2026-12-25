use serde_json::Value;

use super::output::spill_if_needed;
use super::{ToolCtx, ToolOutput};
use crate::tools::{files, shell};

/// Run a built-in tool by name.
///
/// Unknown names return an error `ToolOutput` rather than panicking. Outputs
/// larger than [`MAX_OUTPUT`] are saved to disk and replaced by a preview.
pub async fn execute(name: &str, input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let out = match name {
        "read" => files::read(input, ctx),
        "write" => files::write(input, ctx),
        "edit" => files::edit(input, ctx),
        "bash" => files::bash(input, ctx).await,
        "process" => shell::process(input, ctx).await,
        "agent" => ToolOutput::err(
            "the agent tool runs through the turn loop (it spawns a child session); it cannot run as a direct tool call",
        ),
        "codemode" => ToolOutput::err("codemode must be invoked through the turn loop"),
        "list_mcp_resources" | "read_mcp_resource" => ToolOutput::err(
            "MCP resource tools run through the turn loop (they need the MCP supervisor)",
        ),
        other => ToolOutput::err(format!(
            "unknown tool `{other}`; available: read, write, edit, bash, process, agent, codemode"
        )),
    };
    spill_if_needed(name, out, ctx)
}
