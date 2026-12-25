use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::error::SubagentError;
use super::profile::{Context, DEFAULT_CONTEXT};

/// A parsed agent-tool call (the single built-in worker type).
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnRequest {
    pub task: String,
    pub description: String,
    pub context: Context,
    pub background: bool,
    pub worktree: bool,
    pub output_schema: Option<Value>,
}

/// Parse and validate agent tool input (oi start() validation order
/// after the mode/depth gate).
pub fn parse_spawn_request(input: &Value) -> Result<SpawnRequest, SubagentError> {
    let task = input
        .get("task")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .to_owned();
    if task.is_empty() {
        return Err(SubagentError::EmptyTask);
    }
    // There is one agent type (worker); any `type` input is ignored.
    let context = match input.get("context").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => {
            Context::parse(s).ok_or_else(|| SubagentError::InvalidContext(s.to_owned()))?
        }
        _ => DEFAULT_CONTEXT,
    };
    let worktree = match input.get("isolation").and_then(Value::as_str) {
        Some("worktree") => true,
        Some("none" | "") | None => false,
        Some(other) => {
            return Err(SubagentError::InvalidIsolation(other.to_owned()));
        }
    };
    // Background is the default (OIR-94): only an explicit `background: false`
    // runs the child in the foreground and waits for its report.
    let background = !matches!(input.get("background"), Some(Value::Bool(false)));
    let description = input
        .get("description")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map_or_else(
            || first_chars(task.lines().next().unwrap_or(""), 60),
            ToOwned::to_owned,
        );
    let output_schema = input
        .get("output_schema")
        .filter(|v| v.is_object())
        .cloned();
    Ok(SpawnRequest {
        task,
        description,
        context,
        background,
        worktree,
        output_schema,
    })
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

/// System-prompt addition for a structured report (empty when no schema).
pub fn schema_instructions(output_schema: Option<&Value>) -> String {
    match output_schema {
        Some(schema) => format!(
            "Your final message must be a single JSON value (no prose around it) matching this JSON Schema:\n{schema}"
        ),
        None => String::new(),
    }
}
