use std::path::Path;

use serde_json::Value;

use crate::kernel::hooks::{self, HookEvent, HookSpec};

use super::types::ConfigError;

/// Parses the `hooks` config key: an object keyed by event name whose values
/// are lists of command strings or `{command, matcher?, timeout_ms?}` objects.
/// Specs append to `cfg.hooks` in file order with the layer's `trusted` flag.
pub(super) fn hooks_value(
    path: &Path,
    value: &Value,
    trusted: bool,
) -> Result<Vec<HookSpec>, ConfigError> {
    let map = value.as_object().ok_or_else(|| ConfigError::InvalidType {
        path: path.to_path_buf(),
        key: "hooks".to_string(),
        expected: "an object keyed by event",
    })?;
    let mut out = Vec::new();
    for (event_name, list_value) in map {
        let event = HookEvent::parse(event_name).ok_or_else(|| ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: format!("hooks.{event_name}"),
            message: format!(
                "unknown hook event {event_name:?} (expected session_start, user_prompt, before_tool, after_tool, stop, or notification)"
            ),
        })?;
        let list = list_value
            .as_array()
            .ok_or_else(|| ConfigError::InvalidType {
                path: path.to_path_buf(),
                key: format!("hooks.{event_name}"),
                expected: "a list",
            })?;
        for item in list {
            let (command, matcher, timeout_ms) = match item {
                Value::String(s) => (s.clone(), String::new(), hooks::DEFAULT_TIMEOUT_MS),
                Value::Object(obj) => {
                    let command = obj
                        .get("command")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let matcher = obj
                        .get("matcher")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_owned();
                    let timeout = obj
                        .get("timeout_ms")
                        .and_then(Value::as_i64)
                        .unwrap_or(i64::from(hooks::DEFAULT_TIMEOUT_MS));
                    let clamped_range = timeout.clamp(
                        i64::from(hooks::MIN_TIMEOUT_MS),
                        i64::from(hooks::MAX_TIMEOUT_MS),
                    );
                    let clamped = u32::try_from(clamped_range).unwrap_or(0);
                    (command, matcher, clamped)
                }
                _ => {
                    return Err(ConfigError::InvalidValue {
                        path: path.to_path_buf(),
                        key: format!("hooks.{event_name}"),
                        message: "each hook must be a command string or an object {command, matcher?, timeout_ms?}"
                            .to_string(),
                    });
                }
            };
            if command.is_empty() {
                return Err(ConfigError::InvalidValue {
                    path: path.to_path_buf(),
                    key: format!("hooks.{event_name}"),
                    message: "every hook needs a command".to_string(),
                });
            }
            out.push(HookSpec {
                event,
                command,
                matcher,
                timeout_ms,
                trusted,
            });
        }
    }
    Ok(out)
}
