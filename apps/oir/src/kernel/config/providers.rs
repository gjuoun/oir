//! Explicit provider config parsing (OIR-65).
//!
//! providers.<name>: api (required, one of four canonical values),
//! base_url (required, non-empty), credential api_key (literal,
//! `${VAR}` interpolation, or `!command` — OIR-191). The old
//! `api_key_env` key is treated equivalently to `api_key: "${VAR}"` (prefer the ${VAR} spelling).
//! models.<id> parsing lives in `models.rs` (OIR-67).

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use super::resolve_value::resolve_config_string;
use super::types::ConfigError;
use crate::kernel::catalog::{Credential, ModelCaps, WireApi};

/// One configured provider.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProviderConfig {
    pub api: WireApi,
    pub base_url: String,
    pub credential: Credential,
}

/// One configured model: its provider plus capability caps.
#[derive(Debug, Clone, PartialEq)]
pub struct ModelConfig {
    pub provider: String,
    pub caps: ModelCaps,
}

/// Reads `field` as a non-empty string; `required` makes a missing field an
/// error instead of `None`.
fn string_field(
    path: &Path,
    obj: &serde_json::Map<String, Value>,
    parent_key: &str,
    field: &str,
    required: bool,
) -> Result<Option<String>, ConfigError> {
    let key = format!("{parent_key}.{field}");
    let Some(value) = obj.get(field) else {
        if required {
            return Err(ConfigError::invalid_value(
                path,
                key,
                format!("missing required {field}"),
            ));
        }
        return Ok(None);
    };
    let s = crate::kernel::config::models::fields::nonempty_string(
        path,
        &key,
        value,
        &format!("{field} must be a non-empty string"),
    )?;
    Ok(Some(s))
}

/// Parses a providers object into typed ProviderConfig entries.
pub(super) fn parse_providers(
    path: &Path,
    value: &Value,
    env: &BTreeMap<String, String>,
) -> Result<BTreeMap<String, ProviderConfig>, ConfigError> {
    let Some(root) = value.as_object() else {
        return Err(ConfigError::invalid_type(path, "providers", "an object"));
    };
    let mut out = BTreeMap::new();
    for (name, entry) in root {
        let parent = format!("providers.{name}");
        let Some(obj) = entry.as_object() else {
            return Err(ConfigError::invalid_type(path, parent, "an object"));
        };
        let api_raw = string_field(path, obj, &parent, "api", true)?.unwrap_or_default();
        let api = WireApi::parse(&api_raw).ok_or_else(|| {
            ConfigError::invalid_value(
                path,
                format!("{parent}.api"),
                format!(
                    "unknown api {api_raw:?} (expected one of openai-compatible, anthropic, responses, gemini)"
                ),
            )
        })?;
        let base_url_raw = string_field(path, obj, &parent, "base_url", true)?.unwrap_or_default();
        let base_url =
            resolve_config_string(path, &format!("{parent}.base_url"), &base_url_raw, env)?;
        let api_key = string_field(path, obj, &parent, "api_key", false)?;
        let api_key_env = string_field(path, obj, &parent, "api_key_env", false)?;
        if api_key.is_some() && api_key_env.is_some() {
            return Err(ConfigError::invalid_value(
                path,
                parent.clone(),
                "only one of api_key / api_key_env may be set",
            ));
        }
        let credential = match (api_key, api_key_env) {
            (Some(raw_key), None) => Credential::ApiKey(resolve_config_string(
                path,
                &format!("{parent}.api_key"),
                &raw_key,
                env,
            )?),
            (None, Some(var)) => {
                // Equivalent legacy handling (OIR-191): `api_key_env: "VAR"`
                // means `api_key: "${VAR}"`; prefer the ${VAR} spelling.
                let key = env.get(var.as_str()).filter(|v| !v.is_empty()).ok_or_else(|| {
                    ConfigError::invalid_value(
                        path,
                        format!("{parent}.api_key_env"),
                        format!(
                            "environment variable {var} is not set (from api_key_env; replace `api_key_env: \"{var}\"` with `api_key: \"${{{var}}}\"`)"
                        ),
                    )
                })?;
                Credential::ApiKey(key.clone())
            }
            (None, None) => {
                return Err(ConfigError::invalid_value(
                    path,
                    parent,
                    "missing credential: set api_key (a literal, a ${VAR} interpolation, or a !command)",
                ));
            }
            (Some(_), Some(_)) => unreachable!("both-present handled above"),
        };
        if let Credential::ApiKey(key) = &credential
            && key.trim().is_empty()
        {
            return Err(ConfigError::invalid_value(
                path,
                format!("{parent}.api_key"),
                "api_key must resolve to a non-empty string",
            ));
        }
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
