use serde_json::Value;

use super::output::spill_if_needed;
use super::{ToolCtx, ToolOutput};
use crate::tools::{files, shell};

/// Run a built-in tool by name.
///
/// Unknown names return an error `ToolOutput` rather than panicking. Outputs
/// larger than the tool's per-tool cap ([`policy_for`]) are saved to disk
/// and replaced by a preview; write/edit are never capped.
pub async fn execute(name: &str, input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let out = match name {
        "read" => files::read(input, ctx),
        "media_read" => files::media_read(input, ctx),
        "write" => files::write(input, ctx),
        "edit" => files::edit(input, ctx),
        "bash" => files::bash(input, ctx).await,
        "process" => shell::process(input, ctx).await,
        "agent_prompt" | "agent_steer" | "agent_kill" | "agent" => ToolOutput::err(
            "the agent tools run through the turn loop (they spawn a subagent job); they cannot run as a direct tool call",
        ),
        "job_list" | "job_status" | "job_kill" => ToolOutput::err(
            "the job tools run through the turn loop (they read the session store and job registry); they cannot run as a direct tool call",
        ),
        "peer_prompt" | "peer_steer" | "peer_kill" => ToolOutput::err(
            "the peer tools run through the turn loop (they spawn a peer job); they cannot run as a direct tool call",
        ),
        "codemode" => ToolOutput::err("codemode must be invoked through the turn loop"),
        other => ToolOutput::err(format!(
            "unknown tool `{other}`; available: read, media_read, write, edit, bash, job_list, job_status, job_kill, process, agent_prompt, agent_steer, agent_kill, peer_prompt, peer_steer, peer_kill, codemode"
        )),
    };
    spill_if_needed(name, out, ctx)
}
