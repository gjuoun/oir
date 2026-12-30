use std::path::{Path, PathBuf};

use serde_json::Value;

use super::error::SubagentError;
use super::profile::{Context, DEFAULT_CONTEXT};
use super::template::{Template, lookup_template, template_names};
use super::{LEGACY_TOOL_NAME, action_for_tool};

/// The verb of one agent-tool call (ACP-aligned vocabulary: one verb
/// that sends text, one that terminates).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AgentAction {
    /// Send a task: no `job_id` starts a new subagent job; with `job_id`
    /// it continues a finished job in the same subagent session.
    #[default]
    Prompt,
    /// Send instructions to a running/queued job (by `job_id`).
    Steer,
    /// Terminate a job's running turn; the subagent session stays alive.
    Kill,
}

impl AgentAction {
    pub fn parse(s: &str) -> Option<AgentAction> {
        match s.trim().to_ascii_lowercase().as_str() {
            "prompt" | "run" | "resume" | "continue" | "start" => Some(AgentAction::Prompt),
            "steer" => Some(AgentAction::Steer),
            "kill" | "stop" | "cancel" => Some(AgentAction::Kill),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            AgentAction::Prompt => "prompt",
            AgentAction::Steer => "steer",
            AgentAction::Kill => "kill",
        }
    }
}

/// A parsed agent-tool call against a template registry.
#[derive(Debug, Clone, PartialEq)]
pub struct AgentRequest {
    pub action: AgentAction,
    pub task: String,
    /// Preset (template) name. Required when starting a new job (no
    /// `job_id`); empty when omitted for a resume/steer/kill call.
    pub preset: String,
    /// True when the caller named `preset` explicitly.
    pub preset_explicit: bool,
    /// Existing subagent job to continue/steer (prompt) or kill.
    pub job_id: Option<String>,
    /// Working directory for a new job; None = inherit the parent cwd.
    /// Ignored when `job_id` continues an existing job.
    pub workdir: Option<String>,
    pub context: Context,
    /// Optional user-chosen name for a new job; `None` when omitted
    /// or when `job_id` continues an existing job (ignored then).
    pub name: Option<String>,
    /// Optional per-job timeout in milliseconds (prompt only; applies to
    /// new and continued jobs).
    pub timeout_ms: Option<u64>,
}

fn timeout_arg(input: &Value) -> Result<Option<u64>, SubagentError> {
    match input.get("timeout_ms") {
        None | Some(Value::Null) => Ok(None),
        Some(v) => match v.as_u64() {
            Some(ms) if crate::kernel::jobs::valid_timeout_ms(ms) => Ok(Some(ms)),
            _ => Err(SubagentError::InvalidTimeout(v.to_string())),
        },
    }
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

/// Parse and validate agent tool input against the preset registry.
/// Template defaults fill `context` unless the input sets it explicitly.
/// `type` is ignored (legacy input); `preset` selects the template.
/// Jobs always run in the background (no foreground mode).
pub fn parse_agent_request_for(
    tool_name: &str,
    input: &Value,
    templates: &[Template],
) -> Result<AgentRequest, SubagentError> {
    let action = match action_for_tool(tool_name) {
        Some(action) => action,
        None if tool_name == LEGACY_TOOL_NAME => {
            let action_raw = str_field(input, "action").unwrap_or("prompt");
            AgentAction::parse(action_raw)
                .ok_or_else(|| SubagentError::InvalidAction(action_raw.to_owned()))?
        }
        None => return Err(SubagentError::InvalidAction(tool_name.to_owned())),
    };
    parse_with_action(action, input, templates)
}

/// True when raw input looks like starting a new job (prompt action
/// without any job-id alias), before full preset parsing.
pub fn input_starts_new_job(tool_name: &str, input: &Value) -> bool {
    let action = if let Some(a) = action_for_tool(tool_name) {
        a
    } else {
        let raw = str_field(input, "action").unwrap_or("prompt");
        let Some(a) = AgentAction::parse(raw) else {
            return false;
        };
        a
    };
    action == AgentAction::Prompt
        && !["job_id", "session_id", "child_id", "child", "agent_id"]
            .iter()
            .any(|k| str_field(input, k).is_some())
}

/// Legacy parse: the `action` input field decides (default `prompt`).
/// Kept for internal callers without a tool name (spawn preparation).
pub fn parse_agent_request(
    input: &Value,
    templates: &[Template],
) -> Result<AgentRequest, SubagentError> {
    parse_agent_request_for(LEGACY_TOOL_NAME, input, templates)
}

fn parse_with_action(
    action: AgentAction,
    input: &Value,
    templates: &[Template],
) -> Result<AgentRequest, SubagentError> {
    // Canonical `job_id` first; the older id spellings remain hidden
    // parse aliases (they appear in no schema or description).
    let job_id = str_field(input, "job_id")
        .or_else(|| str_field(input, "session_id"))
        .or_else(|| str_field(input, "child_id"))
        .or_else(|| str_field(input, "child"))
        .or_else(|| str_field(input, "agent_id"))
        .map(ToOwned::to_owned);
    if action != AgentAction::Prompt && job_id.is_none() {
        return Err(SubagentError::MissingJobId);
    }
    let preset_raw = str_field(input, "preset").or_else(|| str_field(input, "subagent"));
    let preset_explicit = preset_raw.is_some();
    let preset = preset_raw.unwrap_or_default().to_owned();
    // With a job_id (or for steer/kill), preset/context do not apply.
    let template = if action == AgentAction::Prompt && job_id.is_none() {
        lookup_template(templates, &preset)
    } else {
        None
    };
    if action == AgentAction::Prompt && job_id.is_none() {
        let mut known = template_names(templates);
        if known.is_empty() {
            known.push("none".to_owned());
        }
        if !preset_explicit {
            return Err(SubagentError::MissingPreset {
                known: known.join(", "),
            });
        }
        if template.is_none() {
            return Err(SubagentError::UnknownPreset {
                found: preset_raw.unwrap_or_default().to_owned(),
                known: known.join(", "),
            });
        }
    }
    let task_raw = match action {
        AgentAction::Prompt | AgentAction::Steer => str_field(input, "task")
            .or_else(|| str_field(input, "instruction"))
            .or_else(|| str_field(input, "message"))
            .unwrap_or(""),
        AgentAction::Kill => "",
    };
    let task = task_raw.trim().to_owned();
    if action != AgentAction::Kill && task.is_empty() {
        return Err(SubagentError::EmptyTask);
    }
    // `context` only applies to a new job; with `job_id` it is ignored.
    let context = if job_id.is_some() {
        DEFAULT_CONTEXT
    } else {
        match str_field(input, "context") {
            Some(s) => {
                Context::parse(s).ok_or_else(|| SubagentError::InvalidContext(s.to_owned()))?
            }
            None => template.map_or(DEFAULT_CONTEXT, |t| t.context),
        }
    };
    // `name` only applies to a new job; with `job_id` it is ignored
    // (continue keeps the stored name; only job_id matters).
    let name = if job_id.is_some() {
        None
    } else {
        match str_field(input, "name") {
            Some(s) if crate::kernel::jobs::valid_name(s) => Some(s.to_owned()),
            Some(s) => return Err(SubagentError::InvalidName(s.to_owned())),
            None => None,
        }
    };
    let timeout_ms = if action == AgentAction::Prompt {
        timeout_arg(input)?
    } else {
        None
    };
    Ok(AgentRequest {
        action,
        task,
        preset,
        preset_explicit,
        job_id,
        timeout_ms,
        // Pure-whitespace counts as absent (str_field trims/filters).
        workdir: str_field(input, "workdir").map(ToOwned::to_owned),
        context,
        name,
    })
}

/// Resolve a requested `workdir` against `parent_cwd`: None inherits
/// the parent; a relative path joins the parent. The result must be
/// an existing directory.
pub fn resolve_workdir(parent_cwd: &Path, workdir: Option<&str>) -> Result<PathBuf, SubagentError> {
    let Some(raw) = workdir.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(parent_cwd.to_path_buf());
    };
    let candidate = if Path::new(raw).is_absolute() {
        PathBuf::from(raw)
    } else {
        parent_cwd.join(raw)
    };
    match std::fs::metadata(&candidate) {
        Ok(m) if m.is_dir() => Ok(candidate),
        Ok(_) => Err(SubagentError::InvalidWorkdir(format!(
            "workdir {:?} is not a directory",
            candidate.display()
        ))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(SubagentError::InvalidWorkdir(
            format!("workdir {:?} does not exist", candidate.display()),
        )),
        Err(e) => Err(SubagentError::InvalidWorkdir(format!(
            "workdir {:?} cannot be accessed: {e}",
            candidate.display()
        ))),
    }
}

/// Parse agent input against the empty registry (kept for callers
/// without a loaded registry; a new job then always fails for lack
/// of a preset, while resume/steer/kill still parse).
pub fn parse_spawn_request(input: &Value) -> Result<SpawnRequest, SubagentError> {
    parse_agent_request(input, &[])
}
