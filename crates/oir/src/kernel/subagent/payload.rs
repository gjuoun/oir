use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::Event;
use crate::kernel::types::kind;

use super::profile::Context;
use super::template::Template;

/// Static lead of the `agent_prompt` description (shared by the codemode
/// tool definitions and the host MCP tool definitions).
const PROMPT_DESCRIPTION: &str = "Delegate a self-contained task to a subagent job (the job sees only the task; parallel within a turn). Always runs in the background: the call returns an ack at once and the job report arrives later as a message. Use for broad searches or independent work; parallel writers need disjoint files. Without job_id it starts a new subagent job with the named preset (preset is required for a new job); with job_id it continues that finished job in the same subagent session (context kept). If that job is still running or queued, use agent_steer instead; to cancel its current turn use agent_kill. Acks and reports carry the job_id for follow-up calls.";

/// Description for the `agent_prompt` tool, listing the templates.
pub fn prompt_description(mode: Subagents, templates: &[Template]) -> String {
    let mut desc = PROMPT_DESCRIPTION.to_owned();
    if templates.is_empty() {
        desc.push_str(" No presets are available.");
    } else {
        desc.push_str("\nAvailable presets:");
        for t in templates {
            desc.push_str("\n- ");
            desc.push_str(&t.name);
            desc.push_str(" \u{2014} ");
            desc.push_str(&t.description);
        }
    }
    if mode == Subagents::Explicit {
        desc.push_str(
            " Only use this tool when the user explicitly asks for subagents or delegation.",
        );
    }
    desc
}

/// Host-mode `agent_prompt` description: static, no per-session preset
/// list (host mode lists the presets in its prompt instead) so every
/// host session reports the same MCP tool schema.
#[must_use]
pub fn host_prompt_description() -> String {
    format!("{PROMPT_DESCRIPTION} The available presets are listed in the <oir-mcp> prompt.")
}

/// Description for the `agent_steer` tool.
pub fn steer_description() -> String {
    "Send instructions to a running or queued subagent job (by job_id from an earlier ack/report): the job sees them at its next step boundary, or when it starts if queued. For a finished job use agent_prompt with job_id to continue it instead.".to_owned()
}

/// Description for the `agent_kill` tool.
pub fn kill_description() -> String {
    "Cancel a subagent job's current turn (by job_id from an earlier ack/report); its report status becomes cancelled and it can be continued afterwards with agent_prompt. Idempotent when the job is idle.".to_owned()
}

/// Input schema for the `agent_prompt` tool.
pub fn prompt_schema(templates: &[Template]) -> Value {
    let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
    let preset_prop = if names.is_empty() {
        json!({"type": "string", "description": "preset (template) name (required for a new job); no presets are available"})
    } else {
        json!({"type": "string", "enum": names, "description": "preset (template) name (required for a new job; omit when job_id continues a finished job); see the tool description for the available presets"})
    };
    prompt_schema_with(&preset_prop)
}

/// Host-mode `agent_prompt` input schema: static (the preset is a free
/// string; the names come from the <oir-mcp> prompt).
#[must_use]
pub fn host_prompt_schema() -> Value {
    prompt_schema_with(&json!({
        "type": "string",
        "description": "preset (template) name (required for a new job; omit when job_id continues a finished job); see the <oir-mcp> prompt for the available presets"
    }))
}

fn prompt_schema_with(preset_prop: &Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "task": {"type": "string", "description": "complete instructions: goal, paths, constraints, what to report"},
            "preset": preset_prop,
            "job_id": {"type": "string", "description": "job_id from an earlier ack/report: continue that finished subagent job; omit to start a new job"},
            "context": {"type": "string", "enum": ["fresh", "fork"], "description": "fresh (default): start with only the task; fork: start from this whole conversation (new jobs only; ignored when job_id is given)"}
        },
        "required": ["task"]
    })
}

/// Input schema for the `agent_steer` tool.
pub fn steer_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "task": {"type": "string", "description": "instructions to send to the running/queued subagent job"},
            "job_id": {"type": "string", "description": "job_id from an earlier ack/report"}
        },
        "required": ["task", "job_id"]
    })
}

/// Input schema for the `agent_kill` tool.
pub fn kill_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "job_id": {"type": "string", "description": "job_id from an earlier ack/report"}
        },
        "required": ["job_id"]
    })
}

/// agent_spawn payload; `job_id` is the subagent job id, `preset` the
/// template name, `description` the template description (or empty).
#[allow(clippy::too_many_arguments)]
pub fn spawn_payload(
    call_id: &str,
    job_id: &str,
    preset: &str,
    description: &str,
    context: Context,
    model: &str,
) -> String {
    json!({
        "call_id": call_id,
        "job_id": job_id,
        "preset": preset,
        "description": description,
        "context": context.as_str(),
        "model": model,
    })
    .to_string()
}

/// agent_report payload (+ OIR-117 `path`: the saved report file, empty
/// when nothing was written; `description` is the template description).
#[allow(clippy::too_many_arguments)]
pub fn report_payload(
    job_id: &str,
    preset: &str,
    description: &str,
    status: &str,
    report: &str,
    footer: &str,
    path: &str,
    usage: &Value,
) -> String {
    json!({
        "job_id": job_id,
        "preset": preset,
        "description": description,
        "status": status,
        "report": report,
        "footer": footer,
        "path": path,
        "usage": usage,
    })
    .to_string()
}

/// Final assistant text on the job's own branch: scan reverse for the
/// newest assistant event belonging to job_sid, stopping at
/// inherited fork history (oi lastReport).
pub fn last_report(events: &[Event], job_sid: &str) -> String {
    for ev in events.iter().rev() {
        if ev.session_id != job_sid {
            break;
        }
        if ev.kind != kind::ASSISTANT {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(&ev.payload) else {
            continue;
        };
        let Some(content) = v.get("content").and_then(Value::as_array) else {
            continue;
        };
        let mut out = String::new();
        for blk in content {
            if blk.get("type").and_then(Value::as_str) == Some("text")
                && let Some(t) = blk.get("text").and_then(Value::as_str)
            {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(t);
            }
        }
        let trimmed = out.trim();
        if !trimmed.is_empty() {
            return trimmed.to_owned();
        }
    }
    String::new()
}
