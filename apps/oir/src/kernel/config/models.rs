//! Model config parsing (OIR-67): pi-aligned `models.<id>` fields.
//!
//! Unknown top-level model keys and unknown compat keys are ignored; known
//! keys with a wrong type or invalid value error naming `models.<id>.<field>`.

pub(crate) mod fields;

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::providers::ModelConfig;
use super::types::ConfigError;
use super::values::{positive_i64_value, string_list, u32_value};
use crate::kernel::catalog::{DEFAULT_CONTEXT_WINDOW, DEFAULT_MAX_TOKENS, FastMode, ModelCaps};
use fields::{
    enum_field, nonempty_string, parse_compat, parse_cost, parse_input, parse_name,
    parse_thinking_level_map,
};

/// Parses a models object into typed ModelConfig entries. Unknown keys
/// inside a model entry are ignored.
pub(super) fn parse_models(
    path: &Path,
    value: &Value,
) -> Result<BTreeMap<String, ModelConfig>, ConfigError> {
    let Some(root) = value.as_object() else {
        return Err(ConfigError::invalid_type(path, "models", "an object"));
    };
    let mut out = BTreeMap::new();
    for (id, entry) in root {
        let parent = format!("models.{id}");
        let Some(obj) = entry.as_object() else {
            return Err(ConfigError::invalid_type(path, parent, "an object"));
        };
        let provider = match obj.get("provider") {
            Some(v) => nonempty_string(
                path,
                &format!("{parent}.provider"),
                v,
                "provider must be a non-empty string",
            )?,
            None => {
                return Err(ConfigError::invalid_value(
                    path,
                    format!("{parent}.provider"),
                    "missing required provider",
                ));
            }
        };
        let reasoning = match obj.get("reasoning") {
            None => true,
            Some(Value::Bool(b)) => *b,
            Some(_) => {
                return Err(ConfigError::invalid_type(
                    path,
                    format!("{parent}.reasoning"),
                    "a boolean",
                ));
            }
        };
        let efforts = match obj.get("efforts") {
            None => Vec::new(),
            Some(v) => string_list(path, &format!("{parent}.efforts"), v)?,
        };
        let fast = enum_field(
            path,
            obj,
            &parent,
            "fast",
            "expected one of speed, service_tier, none",
            FastMode::parse,
        )?
        .unwrap_or(FastMode::None);
        let fast_tier = match obj.get("fast_tier") {
            None => "priority".to_string(),
            Some(v) => nonempty_string(
                path,
                &format!("{parent}.fast_tier"),
                v,
                "fast_tier must be a non-empty string",
            )?,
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
