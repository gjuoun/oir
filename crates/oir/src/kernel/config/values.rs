use std::path::Path;

use serde_json::Value;

use super::types::{ConfigError, Subagents};

pub(super) fn string_value(path: &Path, key: &str, value: &Value) -> Result<String, ConfigError> {
    match value {
        Value::String(s) => Ok(s.clone()),
        _ => Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: key.to_string(),
            expected: "a string",
        }),
    }
}

pub(super) fn bool_value(path: &Path, key: &str, value: &Value) -> Result<bool, ConfigError> {
    match value {
        Value::Bool(b) => Ok(*b),
        _ => Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: key.to_string(),
            expected: "a boolean",
        }),
    }
}

pub(super) fn positive_i64_value(
    path: &Path,
    key: &str,
    value: &Value,
) -> Result<i64, ConfigError> {
    if let Value::Number(n) = value
        && let Some(v) = n.as_i64()
        && v > 0
    {
        return Ok(v);
    }
    Err(ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key: key.to_string(),
        message: format!("expected a positive integer, got {value}"),
    })
}

pub(super) fn subagents_value(path: &Path, value: &Value) -> Result<Subagents, ConfigError> {
    // Disabling subagents in config is an explicit error, never a
    // silent mode (with no templates the agent tools are hidden anyway).
    if matches!(value, Value::Bool(false)) || value.as_str() == Some("off") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "subagents".to_string(),
            message:
                "subagents cannot be disabled: remove all agent templates to hide the agent tools"
                    .to_string(),
        });
    }
    match value {
        Value::Bool(true) => Ok(Subagents::On),
        Value::String(s) => Subagents::parse(s).ok_or_else(|| ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "subagents".to_string(),
            message: format!("unknown subagents value {s:?} (expected on or explicit)"),
        }),
        _ => Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: "subagents".to_string(),
            expected: "a boolean or string",
        }),
    }
}

pub(super) fn u32_value(
    path: &Path,
    key: &str,
    value: &Value,
    min: u32,
) -> Result<u32, ConfigError> {
    let Some(n) = value.as_u64() else {
        // Distinguish wrong-type from out-of-range so the key is named either way.
        return Err(if value.is_number() {
            ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: key.to_string(),
                message: format!("{key} must be an integer >= {min}"),
            }
        } else {
            ConfigError::InvalidType {
                path: path.to_path_buf(),
                key: key.to_string(),
                expected: "an integer",
            }
        });
    };
    let v = u32::try_from(n).map_err(|_| ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key: key.to_string(),
        message: format!("{key} must be an integer >= {min}"),
    })?;
    if v < min {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: key.to_string(),
            message: format!("{key} must be an integer >= {min}"),
        });
    }
    Ok(v)
}

pub(super) fn u8_value(path: &Path, key: &str, value: &Value) -> Result<u8, ConfigError> {
    let Some(n) = value.as_u64() else {
        return Err(if value.is_number() {
            ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: key.to_string(),
                message: format!("{key} must be an integer between 0 and 255"),
            }
        } else {
            ConfigError::InvalidType {
                path: path.to_path_buf(),
                key: key.to_string(),
                expected: "an integer",
            }
        });
    };
    u8::try_from(n).map_err(|_| ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key: key.to_string(),
        message: format!("{key} must be an integer between 0 and 255"),
    })
}

pub(super) fn nonneg_u32(path: &Path, key: &str, value: &Value) -> Result<u32, ConfigError> {
    let n = value.as_u64().ok_or_else(|| ConfigError::InvalidType {
        path: path.to_path_buf(),
        key: key.to_string(),
        expected: "a non-negative integer",
    })?;
    u32::try_from(n).map_err(|_| ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key: key.to_string(),
        message: format!("{n} is out of range"),
    })
}

pub(super) fn nonneg_f64_value(path: &Path, key: &str, value: &Value) -> Result<f64, ConfigError> {
    let Some(n) = value.as_f64() else {
        return Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: key.to_string(),
            expected: "a number",
        });
    };
    if !n.is_finite() || n < 0.0 {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: key.to_string(),
            message: format!("{key} must be a non-negative finite number"),
        });
    }
    Ok(n)
}

/// A boolean or the strings `on`/`true`/`off`/`false` (the `fast` spelling).
pub(super) fn on_off_value(path: &Path, key: &str, value: &Value) -> Result<bool, ConfigError> {
    match value {
        Value::Bool(b) => Ok(*b),
        Value::String(s) => match s.as_str() {
            "on" | "true" => Ok(true),
            "off" | "false" => Ok(false),
            _ => Err(ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: key.to_string(),
                message: format!("expected true/false or on/off/true/false, got {s:?}"),
            }),
        },
        _ => Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: key.to_string(),
            expected: "a boolean or string",
        }),
    }
}

pub(super) fn string_list(
    path: &Path,
    key: &str,
    value: &Value,
) -> Result<Vec<String>, ConfigError> {
    let arr = value.as_array().ok_or_else(|| ConfigError::InvalidType {
        path: path.to_path_buf(),
        key: key.to_string(),
        expected: "an array of strings",
    })?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        match item.as_str() {
            Some(s) => out.push(s.to_owned()),
            None => {
                return Err(ConfigError::InvalidType {
                    path: path.to_path_buf(),
                    key: key.to_string(),
                    expected: "an array of strings",
                });
            }
        }
    }
    Ok(out)
}
