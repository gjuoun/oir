//! Field parsers for `models.<id>` (OIR-67).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::{Map, Value};

use super::super::types::ConfigError;
use super::super::values::{bool_value, nonneg_f64_value, string_list, string_value};
use crate::NamedEnum;
use crate::kernel::catalog::{
    Compat, Cost, InputModality, MaxTokensField, PromptCacheKeyMode, SessionAffinityFormat,
    ThinkingLevelMap,
};

const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

/// `string_value` plus a non-empty check with the given error message.
pub(crate) fn nonempty_string(
    path: &Path,
    key: &str,
    value: &Value,
    msg: &str,
) -> Result<String, ConfigError> {
    let s = string_value(path, key, value)?;
    if s.trim().is_empty() {
        return Err(ConfigError::invalid_value(path, key, msg));
    }
    Ok(s)
}

/// An optional string field parsed by `parse`; an unknown value names the
/// full `parent.field` key and the expected spellings.
pub(super) fn enum_field<T>(
    path: &Path,
    obj: &Map<String, Value>,
    parent: &str,
    field: &str,
    expected: &str,
    parse: impl Fn(&str) -> Option<T>,
) -> Result<Option<T>, ConfigError> {
    let Some(v) = obj.get(field) else {
        return Ok(None);
    };
    let key = format!("{parent}.{field}");
    let s = string_value(path, &key, v)?;
    parse(&s).map(Some).ok_or_else(|| {
        ConfigError::invalid_value(path, key, format!("unknown {field} {s:?} ({expected})"))
    })
}

pub(super) fn parse_name(
    path: &Path,
    obj: &Map<String, Value>,
    parent: &str,
) -> Result<Option<String>, ConfigError> {
    let Some(value) = obj.get("name") else {
        return Ok(None);
    };
    let key = format!("{parent}.name");
    Ok(Some(nonempty_string(
        path,
        &key,
        value,
        "name must be a non-empty string",
    )?))
}

pub(super) fn parse_input(
    path: &Path,
    obj: &Map<String, Value>,
    parent: &str,
) -> Result<Vec<InputModality>, ConfigError> {
    let key = format!("{parent}.input");
    let Some(value) = obj.get("input") else {
        return Ok(vec![InputModality::Text]);
    };
    let items = string_list(path, &key, value)?;
    if items.is_empty() {
        return Err(ConfigError::invalid_value(
            path,
            key,
            "input must be a non-empty array",
        ));
    }
    let mut out: Vec<InputModality> = Vec::with_capacity(items.len());
    for item in items {
        let modality = InputModality::parse(&item).ok_or_else(|| {
            ConfigError::invalid_value(
                path,
                key.clone(),
                format!("unknown input modality {item:?} (expected text or image)"),
            )
        })?;
        if !out.contains(&modality) {
            out.push(modality);
        }
    }
    Ok(out)
}

pub(super) fn parse_cost(
    path: &Path,
    obj: &Map<String, Value>,
    parent: &str,
) -> Result<Cost, ConfigError> {
    let key = format!("{parent}.cost");
    let Some(value) = obj.get("cost") else {
        return Ok(Cost::default());
    };
    let Some(map) = value.as_object() else {
        return Err(ConfigError::invalid_type(path, key, "an object"));
    };
    let field = |name: &str| -> Result<f64, ConfigError> {
        match map.get(name) {
            None => Ok(0.0),
            Some(v) => nonneg_f64_value(path, &format!("{key}.{name}"), v),
        }
    };
    Ok(Cost {
        input: field("input")?,
        output: field("output")?,
        cache_read: field("cacheRead")?,
        cache_write: field("cacheWrite")?,
    })
}

pub(super) fn parse_thinking_level_map(
    path: &Path,
    obj: &Map<String, Value>,
    parent: &str,
) -> Result<ThinkingLevelMap, ConfigError> {
    let key = format!("{parent}.thinkingLevelMap");
    let Some(value) = obj.get("thinkingLevelMap") else {
        return Ok(ThinkingLevelMap::default());
    };
    let Some(map) = value.as_object() else {
        return Err(ConfigError::invalid_type(path, key, "an object"));
    };
    let mut levels = BTreeMap::new();
    for (level, v) in map {
        if !THINKING_LEVELS.contains(&level.as_str()) {
            return Err(ConfigError::invalid_value(
                path,
                key.clone(),
                format!(
                    "unknown thinking level {level:?} (expected one of off, minimal, low, medium, high, xhigh, max)"
                ),
            ));
        }
        let entry = match v {
            Value::Null => None,
            Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
            Value::String(_) => {
                return Err(ConfigError::invalid_value(
                    path,
                    format!("{key}.{level}"),
                    "thinking level value must be a non-empty string or null",
                ));
            }
            _ => {
                return Err(ConfigError::invalid_type(
                    path,
                    format!("{key}.{level}"),
                    "a string or null",
                ));
            }
        };
        levels.insert(level.clone(), entry);
    }
    Ok(ThinkingLevelMap { levels })
}

pub(super) fn parse_compat(
    path: &Path,
    obj: &Map<String, Value>,
    parent: &str,
) -> Result<Compat, ConfigError> {
    let key = format!("{parent}.compat");
    let Some(value) = obj.get("compat") else {
        return Ok(Compat::default());
    };
    let Some(map) = value.as_object() else {
        return Err(ConfigError::invalid_type(path, key, "an object"));
    };
    let mut compat = Compat::default();
    let max_tokens_field = enum_field(
        path,
        map,
        &key,
        "maxTokensField",
        "expected max_tokens or max_completion_tokens",
        MaxTokensField::parse,
    )?;
    if let Some(f) = max_tokens_field {
        compat.max_tokens_field = f;
    }
    let bools: [(&str, &mut bool); 6] = [
        ("supportsDeveloperRole", &mut compat.supports_developer_role),
        (
            "supportsReasoningEffort",
            &mut compat.supports_reasoning_effort,
        ),
        (
            "supportsUsageInStreaming",
            &mut compat.supports_usage_in_streaming,
        ),
        ("supportsStrictMode", &mut compat.supports_strict_mode),
        (
            "sendSessionAffinityHeaders",
            &mut compat.send_session_affinity_headers,
        ),
        (
            "supportsLongCacheRetention",
            &mut compat.supports_long_cache_retention,
        ),
    ];
    for (name, slot) in bools {
        if let Some(v) = map.get(name) {
            *slot = bool_value(path, &format!("{key}.{name}"), v)?;
        }
    }
    let affinity = enum_field(
        path,
        map,
        &key,
        "sessionAffinityFormat",
        "expected openai, openai-nosession or openrouter",
        SessionAffinityFormat::parse,
    )?;
    if let Some(f) = affinity {
        compat.session_affinity_format = f;
    }
    let cache_key_mode = enum_field(
        path,
        map,
        &key,
        "promptCacheKeyMode",
        "expected auto, enabled or disabled",
        PromptCacheKeyMode::parse,
    )?;
    if let Some(f) = cache_key_mode {
        compat.prompt_cache_key_mode = f;
    }
    Ok(compat)
}
