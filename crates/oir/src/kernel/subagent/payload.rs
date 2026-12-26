use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::Event;
use crate::kernel::types::kind;

use super::profile::Context;

/// Description for the agent tool (one built-in worker type, no list).
pub fn tool_description(mode: Subagents) -> String {
    let mut desc = "Delegate a self-contained task to a sub-agent (sees only the task; parallel within a turn). Runs in the background by default: returns an ack at once and the report arrives later as a message; pass background: false to wait for the report. Use for broad searches or independent work; parallel writers need disjoint files or isolation \"worktree\".".to_owned();
    if mode == Subagents::Explicit {
        desc.push_str(
            " Only use this tool when the user explicitly asks for sub-agents or delegation.",
        );
    }
    desc
}

/// Input schema for the agent tool (required task, no type field).
pub fn tool_schema(mode: Subagents) -> Value {
    let _ = mode;
    json!({
        "type": "object",
        "properties": {
            "description": {"type": "string", "description": "3-6 words for the user"},
            "task": {"type": "string", "description": "complete instructions: goal, paths, constraints, what to report"},
            "context": {"type": "string", "enum": ["fresh", "fork"], "description": "fork: start from this whole conversation"},
            "background": {"type": "boolean", "description": "default true: start the sub-agent in the background, return an ack at once and get its report later as a message; false: run it in the foreground and wait for the report here"},
            "isolation": {"type": "string", "enum": ["none", "worktree"], "description": "worktree: run in an isolated git worktree; none: share the workspace (default)."},
            "output_schema": {"type": "object", "description": "JSON Schema for a structured report"}
        },
        "required": ["task"]
    })
}

/// agent_spawn payload (oi field-for-field).
#[allow(clippy::too_many_arguments)]
pub fn spawn_payload(
    call_id: &str,
    child: &str,
    agent: &str,
    description: &str,
    context: Context,
    background: bool,
    worktree: &str,
    model: &str,
) -> String {
    json!({
        "call_id": call_id,
        "child": child,
        "agent": agent,
        "description": description,
        "context": context.as_str(),
        "background": background,
        "worktree": worktree,
        "model": model,
    })
    .to_string()
}

/// agent_report payload (oi field-for-field + OIR-117 `path`: the saved
/// report file, empty when nothing was written).
#[allow(clippy::too_many_arguments)]
pub fn report_payload(
    agent_id: &str,
    agent: &str,
    description: &str,
    status: &str,
    report: &str,
    footer: &str,
    path: &str,
    usage: &Value,
) -> String {
    json!({
        "agent_id": agent_id,
        "agent": agent,
        "description": description,
        "status": status,
        "report": report,
        "footer": footer,
        "path": path,
        "usage": usage,
    })
    .to_string()
}

/// Final assistant text on the child's own branch: scan reverse for the
/// newest assistant event belonging to child_sid, stopping at
/// inherited fork history (oi lastReport).
pub fn last_report(events: &[Event], child_sid: &str) -> String {
    for ev in events.iter().rev() {
        if ev.session_id != child_sid {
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
