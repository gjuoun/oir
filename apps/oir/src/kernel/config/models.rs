//! Model config parsing (OIR-67): pi-aligned `models.<id>` fields.
//!
//! Unknown top-level model keys and unknown compat keys are ignored; known
//! keys with a wrong type or invalid value error naming `models.<id>.<field>`.

mod fields;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::providers::ModelConfig;
use super::types::ConfigError;
use super::values::{positive_i64_value, string_list, string_value, u32_value};
use crate::kernel::catalog::{DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS, FastMode, ModelCaps};
use fields::{
    invalid_value, parse_compat, parse_cost, parse_input, parse_name, parse_thinking_level_map,
};

/// Parses a models object into typed ModelConfig entries. Unknown keys
/// inside a model entry are ignored.
pub(super) fn parse_models(
    path: &Path,
    value: &Value,
) -> Result<BTreeMap<String, ModelConfig>, ConfigError> {
    let Some(root) = value.as_object() else {
        return Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: "models".to_string(),
            expected: "an object",
        });
    };
    let mut out = BTreeMap::new();
    for (id, entry) in root {
        let parent = format!("models.{id}");
        let Some(obj) = entry.as_object() else {
            return Err(ConfigError::InvalidType {
                path: path.to_path_buf(),
                key: parent,
                expected: "an object",
            });
        };
        let provider = match obj.get("provider") {
            Some(v) => {
                let key = format!("{parent}.provider");
                let s = string_value(path, &key, v)?;
                if s.trim().is_empty() {
                    return Err(invalid_value(
                        path,
                        key,
                        "provider must be a non-empty string".to_string(),
                    ));
                }
                s
            }
            None => {
                return Err(invalid_value(
                    path,
                    format!("{parent}.provider"),
                    "missing required provider".to_string(),
                ));
            }
        };
        let reasoning = match obj.get("reasoning") {
            None => true,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                return Err(ConfigError::InvalidType {
                    path: path.to_path_buf(),
                    key: format!("{parent}.reasoning"),
                    expected: "a boolean",
                });
            }
        };
        let efforts = match obj.get("efforts") {
            None => Vec::new(),
            Some(v) => string_list(path, &format!("{parent}.efforts"), v)?,
        };
        let fast = match obj.get("fast") {
            None => FastMode::None,
            Some(v) => {
                let key = format!("{parent}.fast");
                let s = string_value(path, &key, v)?;
                FastMode::parse(&s).ok_or_else(|| {
                    invalid_value(
                        path,
                        key,
                        format!("unknown fast {s:?} (expected one of speed, service_tier, none)"),
                    )
                })?
            }
        };
        let fast_tier = match obj.get("fast_tier") {
            None => "priority".to_string(),
            Some(v) => {
                let key = format!("{parent}.fast_tier");
                let s = string_value(path, &key, v)?;
                if s.trim().is_empty() {
                    return Err(invalid_value(
                        path,
                        key,
                        "fast_tier must be a non-empty string".to_string(),
                    ));
                }
                s
            }
        };
        let name = parse_name(path, obj, &parent)?;
        let context_window = match obj.get("contextWindow") {
            None => DEFAULT_CONTEXT_WINDOW,
            Some(v) => positive_i64_value(path, &format!("{parent}.contextWindow"), v)?,
        };
        let max_tokens = match obj.get("maxTokens") {
            None => DEFAULT_MAX_TOKENS,
            Some(v) => u32_value(path, &format!("{parent}.maxTokens"), v, 1)?,
        };
        let input = parse_input(path, obj, &parent)?;
        let cost = parse_cost(path, obj, &parent)?;
        let thinking_level_map = parse_thinking_level_map(path, obj, &parent)?;
        let compat = parse_compat(path, obj, &parent)?;
        let caps = ModelCaps {
            name,
            reasoning,
            efforts,
            fast,
            fast_tier,
            context_window,
            max_tokens,
            input,
            cost,
            thinking_level_map,
            compat,
        };
        out.insert(id.clone(), ModelConfig { provider, caps });
    }
    Ok(out)
}
