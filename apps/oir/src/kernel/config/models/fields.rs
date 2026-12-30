//! Field parsers for `models.<id>` (OIR-67).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::super::types::ConfigError;
use super::super::values::{bool_value, nonneg_f64_value, string_list, string_value};
use crate::kernel::catalog::{
    Compat, Cost, InputModality, MaxTokensField, PromptCacheKeyMode, SessionAffinityFormat,
    ThinkingLevelMap,
};

const THINKING_LEVELS: [&str; 7] = ["off", "minimal", "low", "medium", "high", "xhigh", "max"];

pub(super) fn invalid_value(path: &Path, key: String, message: String) -> ConfigError {
    ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key,
        message,
    }
}

pub(super) fn parse_name(
    path: &Path,
    obj: &serde_json::Map<String, Value>,
    parent: &str,
) -> Result<Option<String>, ConfigError> {
    let key = format!("{parent}.name");
    let Some(value) = obj.get("name") else {
        return Ok(None);
    };
    let s = string_value(path, &key, value)?;
    if s.trim().is_empty() {
        return Err(invalid_value(
            path,
            key,
            "name must be a non-empty string".to_string(),
        ));
    }
    Ok(Some(s))
}

pub(super) fn parse_input(
    path: &Path,
    obj: &serde_json::Map<String, Value>,
    parent: &str,
) -> Result<Vec<InputModality>, ConfigError> {
    let key = format!("{parent}.input");
    let Some(value) = obj.get("input") else {
        return Ok(vec![InputModality::Text]);
    };
    let items = string_list(path, &key, value)?;
    if items.is_empty() {
        return Err(invalid_value(
            path,
            key,
            "input must be a non-empty array".to_string(),
        ));
    }
    let mut out: Vec<InputModality> = Vec::with_capacity(items.len());
    for item in items {
        let modality = InputModality::parse(&item).ok_or_else(|| {
            invalid_value(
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
    obj: &serde_json::Map<String, Value>,
    parent: &str,
) -> Result<Cost, ConfigError> {
    let key = format!("{parent}.cost");
    let Some(value) = obj.get("cost") else {
        return Ok(Cost::default());
    };
    let Some(map) = value.as_object() else {
        return Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key,
            expected: "an object",
        });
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
    obj: &serde_json::Map<String, Value>,
    parent: &str,
) -> Result<ThinkingLevelMap, ConfigError> {
    let key = format!("{parent}.thinkingLevelMap");
    let Some(value) = obj.get("thinkingLevelMap") else {
        return Ok(ThinkingLevelMap::default());
    };
    let Some(map) = value.as_object() else {
        return Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key,
            expected: "an object",
        });
    };
    let mut levels = BTreeMap::new();
    for (level, v) in map {
        if !THINKING_LEVELS.contains(&level.as_str()) {
            return Err(invalid_value(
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
                return Err(invalid_value(
                    path,
                    format!("{key}.{level}"),
                    "thinking level value must be a non-empty string or null".to_string(),
                ));
            }
            _ => {
                return Err(ConfigError::InvalidType {
                    path: path.to_path_buf(),
                    key: format!("{key}.{level}"),
                    expected: "a string or null",
                });
            }
        };
        levels.insert(level.clone(), entry);
    }
    Ok(ThinkingLevelMap { levels })
}

pub(super) fn parse_compat(
    path: &Path,
    obj: &serde_json::Map<String, Value>,
    parent: &str,
) -> Result<Compat, ConfigError> {
    let key = format!("{parent}.compat");
    let Some(value) = obj.get("compat") else {
        return Ok(Compat::default());
    };
    let Some(map) = value.as_object() else {
        return Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key,
            expected: "an object",
        });
    };
    let mut compat = Compat::default();
    if let Some(v) = map.get("maxTokensField") {
        let fkey = format!("{key}.maxTokensField");
        let s = string_value(path, &fkey, v)?;
        compat.max_tokens_field = MaxTokensField::parse(&s).ok_or_else(|| {
            invalid_value(
                path,
                fkey,
                format!(
                    "unknown maxTokensField {s:?} (expected max_tokens or max_completion_tokens)"
                ),
            )
        })?;
    }
    let bool_field = |name: &str, slot: &mut bool| -> Result<(), ConfigError> {
        if let Some(v) = map.get(name) {
            *slot = bool_value(path, &format!("{key}.{name}"), v)?;
        }
        Ok(())
    };
    bool_field("supportsDeveloperRole", &mut compat.supports_developer_role)?;
    bool_field(
        "supportsReasoningEffort",
        &mut compat.supports_reasoning_effort,
    )?;
    bool_field(
        "supportsUsageInStreaming",
        &mut compat.supports_usage_in_streaming,
    )?;
    bool_field("supportsStrictMode", &mut compat.supports_strict_mode)?;
    bool_field(
        "sendSessionAffinityHeaders",
        &mut compat.send_session_affinity_headers,
    )?;
    bool_field(
        "supportsLongCacheRetention",
        &mut compat.supports_long_cache_retention,
    )?;
    if let Some(v) = map.get("sessionAffinityFormat") {
        let fkey = format!("{key}.sessionAffinityFormat");
        let s = string_value(path, &fkey, v)?;
        compat.session_affinity_format = SessionAffinityFormat::parse(&s).ok_or_else(|| {
            invalid_value(
                path,
                fkey,
                format!("unknown sessionAffinityFormat {s:?} (expected openai, openai-nosession or openrouter)"),
            )
        })?;
    }
    if let Some(v) = map.get("promptCacheKeyMode") {
        let fkey = format!("{key}.promptCacheKeyMode");
        let s = string_value(path, &fkey, v)?;
        compat.prompt_cache_key_mode = PromptCacheKeyMode::parse(&s).ok_or_else(|| {
            invalid_value(
                path,
                fkey,
                format!("unknown promptCacheKeyMode {s:?} (expected auto, enabled or disabled)"),
            )
        })?;
    }
    Ok(compat)
}
