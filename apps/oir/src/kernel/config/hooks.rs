use std::path::Path;

use serde_json::Value;

use crate::NamedEnum;
use crate::kernel::hooks::{self, HookEvent, HookSpec};

use super::types::ConfigError;

/// Parses the `hooks` config key: an object keyed by event name whose values
/// are lists of command strings or `{command, matcher?, timeout_ms?}` objects.
/// Specs append to `cfg.hooks` in file order.
pub(super) fn hooks_value(path: &Path, value: &Value) -> Result<Vec<HookSpec>, ConfigError> {
    let map = value
        .as_object()
        .ok_or_else(|| ConfigError::invalid_type(path, "hooks", "an object keyed by event"))?;
    let mut out = Vec::new();
    for (event_name, list_value) in map {
        let key = format!("hooks.{event_name}");
        let event = HookEvent::parse(event_name).ok_or_else(|| {
            ConfigError::invalid_value(
                path,
                &key,
                format!(
                    "unknown hook event {event_name:?} (expected session_start, user_prompt, before_tool, after_tool, stop, or notification)"
                ),
            )
        })?;
        let list = list_value
            .as_array()
            .ok_or_else(|| ConfigError::invalid_type(path, &key, "a list"))?;
        for item in list {
            let (command, matcher, timeout_ms) = match item {
                Value::String(s) => (s.clone(), String::new(), hooks::DEFAULT_TIMEOUT_MS),
                Value::Object(obj) => {
                    let str_of = |field: &str| {
                        obj.get(field)
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_owned()
                    };
                    let timeout = obj
                        .get("timeout_ms")
                        .and_then(Value::as_i64)
                        .unwrap_or(i64::from(hooks::DEFAULT_TIMEOUT_MS));
                    let clamped_range = timeout.clamp(
                        i64::from(hooks::MIN_TIMEOUT_MS),
                        i64::from(hooks::MAX_TIMEOUT_MS),
                    );
                    let clamped = u32::try_from(clamped_range).unwrap_or(0);
                    (str_of("command"), str_of("matcher"), clamped)
                }
                _ => {
                    return Err(ConfigError::invalid_value(
                        path,
                        &key,
                        "each hook must be a command string or an object {command, matcher?, timeout_ms?}",
                    ));
                }
            };
            if command.is_empty() {
                return Err(ConfigError::invalid_value(
                    path,
                    &key,
                    "every hook needs a command",
                ));
            }
            out.push(HookSpec {
                event,
                command,
                matcher,
                timeout_ms,
            });
        }
    }
    Ok(out)
}
