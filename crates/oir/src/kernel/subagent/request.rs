use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use super::error::SubagentError;
use super::profile::{Context, Profile, find_profile};

/// A parsed agent-tool call, validated against the built-in profiles.
#[derive(Debug, Clone, PartialEq)]
pub struct SpawnRequest {
    pub task: String,
    pub description: String,
    pub profile: Profile,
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
    let type_name = input
        .get("type")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .unwrap_or("general");
    let profile = find_profile(type_name).ok_or_else(|| SubagentError::UnknownProfile {
        found: type_name.to_owned(),
    })?;
    let context = match input.get("context").and_then(Value::as_str) {
        Some(s) if !s.is_empty() => {
            Context::parse(s).ok_or_else(|| SubagentError::InvalidContext(s.to_owned()))?
        }
        _ => profile.context,
    };
    let worktree = match input.get("isolation").and_then(Value::as_str) {
        Some("worktree") => true,
        Some("none" | "") | None => profile.worktree,
        Some(other) => {
            return Err(SubagentError::InvalidIsolation(other.to_owned()));
        }
    };
    let background = match input.get("background") {
        Some(Value::Bool(b)) => *b,
        _ => profile.background,
    };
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
        profile,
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

/// System-prompt addition for a child profile body plus output-schema
/// instruction (oi instructions composition).
pub fn profile_instructions(profile: &Profile, output_schema: Option<&Value>) -> String {
    let mut out = profile.body.to_owned();
    if let Some(schema) = output_schema {
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&format!(
            "Your final message must be a single JSON value (no prose around it) matching this JSON Schema:\n{schema}"
        ));
    }
    out
}
