//! Explicit provider/model config parsing (OIR-65).
//!
//! providers.<name>: api (required, one of four canonical values),
//! base_url (required, non-empty), credential api_key xor api_key_env.
//! models.<id>: provider (required), caps reasoning/efforts/fast/fast_tier.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::types::ConfigError;
use super::values::{string_list, string_value};
use crate::kernel::catalog::{Credential, FastMode, ModelCaps, WireApi};

/// One configured provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub api: WireApi,
    pub base_url: String,
    pub credential: Credential,
}

/// One configured model: its provider plus capability caps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelConfig {
    pub provider: String,
    pub caps: ModelCaps,
}

fn invalid_value(path: &Path, key: String, message: String) -> ConfigError {
    ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key,
        message,
    }
}

fn required_string(
    path: &Path,
    obj: &serde_json::Map<String, Value>,
    parent_key: &str,
    field: &str,
) -> Result<String, ConfigError> {
    let key = format!("{parent_key}.{field}");
    let Some(value) = obj.get(field) else {
        return Err(invalid_value(
            path,
            key,
            format!("missing required {field}"),
        ));
    };
    let s = string_value(path, &key, value)?;
    if s.trim().is_empty() {
        return Err(invalid_value(
            path,
            key,
            format!("{field} must be a non-empty string"),
        ));
    }
    Ok(s)
}

fn optional_nonempty_string(
    path: &Path,
    obj: &serde_json::Map<String, Value>,
    parent_key: &str,
    field: &str,
) -> Result<Option<String>, ConfigError> {
    let key = format!("{parent_key}.{field}");
    let Some(value) = obj.get(field) else {
        return Ok(None);
    };
    let s = string_value(path, &key, value)?;
    if s.trim().is_empty() {
        return Err(invalid_value(
            path,
            key,
            format!("{field} must be a non-empty string"),
        ));
    }
    Ok(Some(s))
}

/// Parses a providers object into typed ProviderConfig entries.
pub(super) fn parse_providers(
    path: &Path,
    value: &Value,
) -> Result<BTreeMap<String, ProviderConfig>, ConfigError> {
    let Some(root) = value.as_object() else {
        return Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: "providers".to_string(),
            expected: "an object",
        });
    };
    let mut out = BTreeMap::new();
    for (name, entry) in root {
        let parent = format!("providers.{name}");
        let Some(obj) = entry.as_object() else {
            return Err(ConfigError::InvalidType {
                path: path.to_path_buf(),
                key: parent,
                expected: "an object",
            });
        };
        let api_raw = required_string(path, obj, &parent, "api")?;
        let api = WireApi::parse(&api_raw).ok_or_else(|| {
            invalid_value(
                path,
                format!("{parent}.api"),
                format!(
                    "unknown api {api_raw:?} (expected one of openai-compatible, anthropic, responses, gemini)"
                ),
            )
        })?;
        let base_url = required_string(path, obj, &parent, "base_url")?;
        let api_key = optional_nonempty_string(path, obj, &parent, "api_key")?;
        let api_key_env = optional_nonempty_string(path, obj, &parent, "api_key_env")?;
        let credential = match (api_key, api_key_env) {
            (Some(_), Some(_)) => {
                return Err(invalid_value(
                    path,
                    parent,
                    "only one of api_key / api_key_env may be set".to_string(),
                ));
            }
            (Some(key), None) => Credential::ApiKey(key),
            (None, Some(var)) => Credential::ApiKeyEnv(var),
            (None, None) => {
                return Err(invalid_value(
                    path,
                    parent,
                    "missing credential: set api_key or api_key_env".to_string(),
                ));
            }
        };
        out.insert(
            name.clone(),
            ProviderConfig {
                api,
                base_url,
                credential,
            },
        );
    }
    Ok(out)
}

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
        let provider = required_string(path, obj, &parent, "provider")?;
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
        let caps = ModelCaps {
            reasoning,
            efforts,
            fast,
            fast_tier,
        };
        out.insert(id.clone(), ModelConfig { provider, caps });
    }
    Ok(out)
}
