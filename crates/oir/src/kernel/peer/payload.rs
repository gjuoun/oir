//! Tool schemas and descriptions for the peer tool surface,
//! mirroring the subagent payload shapes (Step 5).

use serde_json::{Value, json};

use super::template::PeerTemplate;

/// Static lead of the `peer_prompt` description (shared by the codemode
/// tool definitions and the host MCP tool definitions).
const PROMPT_DESCRIPTION: &str = "Delegate a self-contained task to a peer job. The peer template picks the kind: type acp runs an external harness in its own process (its own loop, model, and tools, over ACP); type oir runs another oir session in the same daemon, optionally with a different model or effort. Always runs in the background: the call returns an ack JSON at once and the peer report arrives later as a peer-result message. Without job_id it starts a new peer job with the named peer; with job_id it continues that finished peer session (context kept). Pass either job_id or peer, never both. If that job is still running, use peer_steer instead; to cancel its current turn use peer_kill. Model, effort, and mode come from the template, never from tool arguments.";

/// peer_prompt description listing the available peer templates.
#[must_use]
pub fn prompt_description(templates: &[PeerTemplate]) -> String {
    let mut desc = PROMPT_DESCRIPTION.to_owned();
    if templates.is_empty() {
        desc.push_str(" No peers are available.");
    } else {
        desc.push_str("\nAvailable peers:");
        for t in templates {
            desc.push_str(&format!("\n- {}: {}", t.name, t.description));
        }
    }
    desc
}

/// Host-mode `peer_prompt` description: static, no per-session peer list
/// (host mode lists the peers in its prompt instead) so every host
/// session reports the same MCP tool schema.
#[must_use]
pub fn host_prompt_description() -> String {
    format!("{PROMPT_DESCRIPTION} The available peers are listed in the <oir-mcp> prompt.")
}

/// peer_prompt input schema: task required, job_id optional, peer
/// (enum of template names) required only for a new job.
#[must_use]
pub fn prompt_schema(templates: &[PeerTemplate]) -> Value {
    let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
    let peer_prop = if names.is_empty() {
        json!({ "type": "string", "description": "peer template name (required for a new job); no peers are available" })
    } else {
        json!({ "type": "string", "enum": names, "description": "peer template name (required for a new job); see the tool description for the available peers" })
    };
    prompt_schema_with(&peer_prop)
}

/// Host-mode `peer_prompt` input schema: static (the peer is a free string;
/// the names come from the <oir-mcp> prompt).
#[must_use]
pub fn host_prompt_schema() -> Value {
    prompt_schema_with(&json!({
        "type": "string",
        "description": "peer template name (required for a new job); see the <oir-mcp> prompt for the available peers"
    }))
}

fn prompt_schema_with(peer_prop: &Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "task": { "type": "string", "description": "self-contained task for the peer" },
            "job_id": { "type": "string", "description": "peer job id to continue (omit for a new job)" },
            "peer": peer_prop
        },
        "required": ["task"]
    })
}

/// peer_steer description.
#[must_use]
pub fn steer_description() -> &'static str {
    "Steer a running peer job. type oir peers inject the task into the running session at its next step boundary; type acp peers send it as a second session/prompt on the same session (a harness that refuses it while busy gets the text as the next prompt of the same round). The ack has no fallback field when the text reached the running round. When the job is between turns, still starting, or being cancelled, the task is queued behind the current turn and delivered as the next prompt (the ack carries fallback: true). To continue a finished job use peer_prompt with its job_id."
}

/// peer_steer input schema.
#[must_use]
pub fn steer_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "task": { "type": "string", "description": "steering task for the running peer" },
            "job_id": { "type": "string", "description": "running peer job id" }
        },
        "required": ["task", "job_id"]
    })
}

/// peer_kill description.
#[must_use]
pub fn kill_description() -> &'static str {
    "Cancel a running peer job's current turn (its session is retained and can be continued with peer_prompt and its job_id). Queued steer messages still run as the next turn after the cancelled one (except when the job is cancelled while still starting: its queued steers are then dropped with an error report). A missing or unknown job_id is an error; an idle job answers with status idle."
}

/// peer_kill input schema.
#[must_use]
pub fn kill_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "job_id": { "type": "string", "description": "peer job id to cancel" }
        },
        "required": ["job_id"]
    })
}
