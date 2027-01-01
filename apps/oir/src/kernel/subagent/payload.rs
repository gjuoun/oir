use crate::NamedEnum;
use crate::kernel::wire::json::sval_opt;
use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::Event;
use crate::kernel::types::kind;

use super::profile::Context;
use super::template::Template;

/// Static lead of the `agent_prompt` description.
const PROMPT_DESCRIPTION: &str = "Delegate a self-contained task to a subagent job (the job sees only the task; parallel within a turn). Always runs in the background: the call returns an ack at once and the job report arrives later as a message. Use for broad searches or independent work; parallel writers need disjoint files. Without job_id it starts a new subagent job with the named preset (preset is required for a new job); with job_id it continues that finished job in the same subagent session (context kept). If that job is still running or queued, use agent_steer instead; to cancel its current turn use agent_kill. Acks and reports carry the job_id for follow-up calls. Optional workdir sets a new job's working directory (relative paths resolve against this session's cwd; ignored when job_id continues a job). Optional name labels a new job (shown in its result message and job_list; continuing keeps the stored name). Optional timeout_ms (milliseconds) cancels the job when it expires, reporting outcome timeout (starts counting at submit; continue may set a new value or omit for no timeout). Its report arrives as an <agent-result job-id=\u{2026} name=\u{2026} outcome=\u{2026}> message (outcome: ok, error, max_tokens, killed or timeout).";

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

/// Description for the `agent_steer` tool.
pub fn steer_description() -> String {
    "Send instructions to a running or queued subagent job (by job_id from an earlier ack/report): the job sees them at its next step boundary, or when it starts if queued. For a finished job use agent_prompt with job_id to continue it instead.".to_owned()
}

/// Description for the `agent_kill` tool.
pub fn kill_description() -> String {
    "Cancel a subagent job's current turn (by job_id from an earlier ack/report); its report status becomes cancelled and it can be continued afterwards with agent_prompt. Recursively kills the jobs it owns (bash/agent/peer children) and discards queued steer and stale pending results, which will not run afterwards; the parent receives one cancelled report. Idempotent when the job is idle.".to_owned()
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

fn prompt_schema_with(preset_prop: &Value) -> Value {
    json!({
        "type": "object",
        "properties": {
            "task": {"type": "string", "description": "complete instructions: goal, paths, constraints, what to report"},
            "preset": preset_prop,
            "job_id": {"type": "string", "description": "job_id from an earlier ack/report: continue that finished subagent job; omit to start a new job"},
            "context": {"type": "string", "enum": ["fresh", "fork"], "description": "fresh (default): start with only the task; fork: start from this whole conversation (new jobs only; ignored when job_id is given)"},
            "workdir": {"type": "string", "description": "working directory for a new job (its session cwd); omit to inherit this session's cwd (ignored when job_id continues a finished job)"},
            "name": {"type": "string", "pattern": "^[A-Za-z0-9._-]{1,64}$", "description": "optional name for a new job (only for new jobs; shown in the result message and job_list; continuing keeps the stored name, and continue/steer/kill only need job_id)"},
            "timeout_ms": {"type": "integer", "minimum": 1, "description": "optional timeout in milliseconds for this job (new or continued): on expiry the job is cancelled and reports outcome timeout; omit for no timeout"}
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
            if sval_opt(blk, "type") == Some("text")
                && let Some(t) = sval_opt(blk, "text")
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
