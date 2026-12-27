use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::error::SubagentError;
use super::profile::{Context, DEFAULT_CONTEXT};
use super::template::{
    GENERAL_NAME, Template, default_templates, lookup_template, normalize_name, template_names,
};

/// The verb of one agent-tool call (ACP-aligned vocabulary: one verb
/// that sends text, one that terminates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentAction {
    /// Send a task: no `child` starts a new child; with `child` it steers
    /// a running/queued child or continues a finished one.
    #[default]
    Prompt,
    /// Terminate a child's running turn; the session stays alive.
    Kill,
}

impl AgentAction {
    pub fn parse(s: &str) -> Option<AgentAction> {
        match s.trim().to_ascii_lowercase().as_str() {
            "prompt" | "run" | "steer" | "resume" | "continue" | "start" => {
                Some(AgentAction::Prompt)
            }
            "kill" | "stop" | "cancel" => Some(AgentAction::Kill),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AgentAction::Prompt => "prompt",
            AgentAction::Kill => "kill",
        }
    }
}

/// A parsed agent-tool call against a template registry.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentRequest {
    pub action: AgentAction,
    pub task: String,
    pub description: String,
    /// Template name (normalized; legacy `worker` reads as `general`).
    pub subagent: String,
    /// True when the caller named `subagent` explicitly.
    pub subagent_explicit: bool,
    /// Existing child to continue/steer (prompt) or kill.
    pub child: Option<String>,
    pub context: Context,
    pub background: bool,
}

/// Backward-compatible alias: a spawn request is an agent request whose
/// action is `prompt`.
pub type SpawnRequest = AgentRequest;

fn str_field<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

/// Parse and validate agent tool input against the template registry.
/// Template defaults fill `context`/`background` unless the input sets
/// them explicitly. `type` is ignored (legacy input); `subagent` selects
/// the template.
pub fn parse_agent_request(
    input: &Value,
    templates: &[Template],
) -> Result<AgentRequest, SubagentError> {
    let action_raw = str_field(input, "action").unwrap_or("prompt");
    let action = AgentAction::parse(action_raw)
        .ok_or_else(|| SubagentError::InvalidAction(action_raw.to_owned()))?;
    let child = str_field(input, "child")
        .or_else(|| str_field(input, "session_id"))
        .or_else(|| str_field(input, "child_id"))
        .or_else(|| str_field(input, "job_id"))
        .or_else(|| str_field(input, "agent_id"))
        .map(ToOwned::to_owned);
    if action == AgentAction::Kill && child.is_none() {
        return Err(SubagentError::MissingChild);
    }
    let subagent_raw = str_field(input, "subagent");
    let subagent_explicit = subagent_raw.is_some();
    let subagent = subagent_raw.map_or_else(|| GENERAL_NAME.to_owned(), normalize_name);
    // With a child, subagent/context do not apply (continue/steer).
    let template = if child.is_none() {
        lookup_template(templates, &subagent)
    } else {
        None
    };
    if action == AgentAction::Prompt && child.is_none() && subagent_explicit && template.is_none() {
        let mut known = template_names(templates);
        if known.is_empty() {
            known.push("none".to_owned());
        }
        return Err(SubagentError::UnknownProfile {
            found: subagent_raw.unwrap_or_default().to_owned(),
            known: known.join(", "),
        });
    }
    let task_raw = match action {
        AgentAction::Prompt => str_field(input, "task")
            .or_else(|| str_field(input, "instruction"))
            .or_else(|| str_field(input, "message"))
            .unwrap_or(""),
        AgentAction::Kill => "",
    };
    let task = task_raw.trim().to_owned();
    if action == AgentAction::Prompt && task.is_empty() {
        return Err(SubagentError::EmptyTask);
    }
    // `context` only applies to a new child; with `child` it is ignored.
    let context = if child.is_some() {
        DEFAULT_CONTEXT
    } else {
        match str_field(input, "context") {
            Some(s) => {
                Context::parse(s).ok_or_else(|| SubagentError::InvalidContext(s.to_owned()))?
            }
            None => template.map_or(DEFAULT_CONTEXT, |t| t.context),
        }
    };
    let background = match input.get("background") {
        Some(Value::Bool(b)) => *b,
        _ => template.is_none_or(|t| t.background),
    };
    let description = str_field(input, "description").map_or_else(
        || match action {
            AgentAction::Kill => format!("kill {}", child.as_deref().unwrap_or("agent")),
            AgentAction::Prompt => first_chars(task.lines().next().unwrap_or(""), 60),
        },
        ToOwned::to_owned,
    );
    Ok(AgentRequest {
        action,
        task,
        description,
        subagent,
        subagent_explicit,
        child,
        context,
        background,
    })
}

/// Parse agent input against the built-in `general` registry only
/// (kept for callers without a loaded registry).
pub fn parse_spawn_request(input: &Value) -> Result<SpawnRequest, SubagentError> {
    parse_agent_request(input, &default_templates())
}

fn first_chars(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}

pub(super) fn new_child_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    format!("s_{nanos}_{seq}")
}
