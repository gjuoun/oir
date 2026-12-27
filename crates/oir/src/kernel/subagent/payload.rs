use serde_json::{Value, json};

use crate::kernel::config::Subagents;
use crate::kernel::store::Event;
use crate::kernel::types::kind;

use super::profile::Context;
use super::template::Template;

/// Description for the agent tool, listing the available templates.
pub fn tool_description(mode: Subagents, templates: &[Template]) -> String {
    let mut desc = "Delegate a self-contained task to a sub-agent (sees only the task; parallel within a turn). Runs in the background by default: returns an ack at once and the report arrives later as a message; pass background: false to wait for the report. Use for broad searches or independent work; parallel writers need disjoint files. Actions: action prompt (default) starts a new child, or with child steers that child while it is running/queued and continues it (same session) once finished; action kill with child terminates its running turn (report status cancelled; prompt it later to continue). Acks and reports carry the child id for follow-up calls.".to_owned();
    if templates.is_empty() {
        desc.push_str(" No sub-agents are available.");
    } else {
        desc.push_str("\nAvailable sub-agents:");
        for t in templates {
            desc.push_str("\n- ");
            desc.push_str(&t.name);
            desc.push_str(" \u{2014} ");
            desc.push_str(&t.description);
        }
    }
    if mode == Subagents::Explicit {
        desc.push_str(
            " Only use this tool when the user explicitly asks for sub-agents or delegation.",
        );
    }
    desc
}

/// Input schema for the agent tool. `task` is required by the parser for
/// prompt (not kill), so it is not in JSON-schema `required`.
pub fn tool_schema(mode: Subagents, templates: &[Template]) -> Value {
    let _ = mode;
    let names: Vec<&str> = templates.iter().map(|t| t.name.as_str()).collect();
    let subagent_prop = if names.is_empty() {
        json!({"type": "string", "description": "template name (default general); no templates are available"})
    } else {
        json!({"type": "string", "enum": names, "description": "template name (default general; only for a new child); see the tool description for what each template does"})
    };
    json!({
        "type": "object",
        "properties": {
            "task": {"type": "string", "description": "complete instructions: goal, paths, constraints, what to report (required for prompt; unused for kill)"},
            "description": {"type": "string", "description": "3-6 words for the user"},
            "subagent": subagent_prop,
            "action": {"type": "string", "enum": ["prompt", "kill"], "description": "prompt (default): start a new child; with child, steer it while running/queued or continue it when finished (same session, context kept); kill: terminate the child named by child (status cancelled, resumable)"},
            "child": {"type": "string", "description": "child id from an earlier ack/report: with prompt, continue/steer that child; with kill, terminate it (aliases: session_id, child_id, job_id)"},
            "context": {"type": "string", "enum": ["fresh", "fork"], "description": "fresh (default): start with only the task; fork: start from this whole conversation (new children only; ignored when child is given)"},
            "background": {"type": "boolean", "description": "default true: start the sub-agent in the background, return an ack at once and get its report later as a message; false: run it in the foreground and wait for the report here"}
        },
        "required": []
    })
}

/// agent_spawn payload (oi field-for-field; `child` is the child id).
#[allow(clippy::too_many_arguments)]
pub fn spawn_payload(
    call_id: &str,
    child: &str,
    agent: &str,
    description: &str,
    context: Context,
    background: bool,
    model: &str,
) -> String {
    json!({
        "call_id": call_id,
        "child": child,
        "agent": agent,
        "description": description,
        "context": context.as_str(),
        "background": background,
        "model": model,
    })
    .to_string()
}

/// agent_report payload (oi field-for-field + OIR-117 `path`: the saved
/// report file, empty when nothing was written; `child` mirrors `agent_id`).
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
        "child": agent_id,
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
