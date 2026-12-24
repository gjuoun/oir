use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::Event;
use crate::kernel::types::kind;

use super::profile::{Context, builtin_profiles, profile_names};

/// Description for the agent tool, listing the built-in profiles.
pub fn tool_description(mode: Subagents) -> String {
    let mut desc = "Delegate a self-contained task to a sub-agent (sees only the task, returns one report; parallel within a turn). Use for broad searches or independent work; do small lookups yourself. Parallel writers need disjoint files or isolation \"worktree\". background reports arrive later.".to_owned();
    if mode == Subagents::Explicit {
        desc.push_str(
            " Only use this tool when the user explicitly asks for sub-agents or delegation.",
        );
    }
    desc.push_str("\nTypes:");
    for p in builtin_profiles() {
        desc.push_str(&format!("\n- {}: {}", p.name, p.description));
    }
    desc
}

/// Input schema for the agent tool (required task).
pub fn tool_schema(mode: Subagents) -> Value {
    let _ = mode;
    let names: Vec<Value> = profile_names().into_iter().map(|n| json!(n)).collect();
    json!({
        "type": "object",
        "properties": {
            "description": {"type": "string", "description": "3-6 words for the user"},
            "task": {"type": "string", "description": "complete instructions: goal, paths, constraints, what to report"},
            "type": {"type": "string", "enum": names},
            "context": {"type": "string", "enum": ["fresh", "fork"], "description": "fork: start from this whole conversation"},
            "background": {"type": "boolean"},
            "isolation": {"type": "string", "enum": ["none", "worktree"]},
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

/// agent_report payload (oi field-for-field).
pub fn report_payload(
    agent_id: &str,
    agent: &str,
    description: &str,
    status: &str,
    report: &str,
    footer: &str,
    usage: &Value,
) -> String {
    json!({
        "agent_id": agent_id,
        "agent": agent,
        "description": description,
        "status": status,
        "report": report,
        "footer": footer,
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
