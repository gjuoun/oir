//! Config file merge, read and 0600 write for onboarding (W-23/W-24).

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value};

use super::Answers;
use super::defaults::SCHEMA_URL;
use crate::kernel::catalog::Credential;

/// Builds the merged config object, preserving existing providers/models and
/// unrelated keys. `model` is only set when currently unset/empty.
pub(crate) fn build_config(mut existing: Map<String, Value>, answers: &Answers) -> Value {
    existing.insert("$schema".to_owned(), Value::String(SCHEMA_URL.to_owned()));
    let model_unset = existing
        .get("model")
        .and_then(Value::as_str)
        .is_none_or(|m| m.trim().is_empty());
    if model_unset && let Some(first) = answers.models.first() {
        existing.insert("model".to_owned(), Value::String(first.clone()));
    }
    let provider = match &answers.credential {
        Credential::ApiKey(key) => serde_json::json!({
            "api": answers.api, "base_url": answers.base_url, "api_key": key,
        }),
        Credential::ApiKeyEnv(var) => serde_json::json!({
            "api": answers.api, "base_url": answers.base_url, "api_key": format!("${{{var}}}"),
        }),
    };
    if !matches!(existing.get("providers"), Some(Value::Object(_))) {
        existing.insert("providers".to_owned(), Value::Object(Map::new()));
    }
    if let Some(Value::Object(providers)) = existing.get_mut("providers") {
        providers.insert(answers.provider.clone(), provider);
    }
    if !matches!(existing.get("models"), Some(Value::Object(_))) {
        existing.insert("models".to_owned(), Value::Object(Map::new()));
    }
    if let Some(Value::Object(models)) = existing.get_mut("models") {
        for model in &answers.models {
            models.insert(
                model.clone(),
                serde_json::json!({ "provider": answers.provider }),
            );
        }
    }
    existing
        .entry("mcp".to_owned())
        .or_insert_with(|| serde_json::json!({ "mcpServers": {} }));
    Value::Object(existing)
}

pub(crate) fn read_existing(path: &Path) -> Result<Map<String, Value>, String> {
    if !path.exists() {
        return Ok(Map::new());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("failed to read {}: {e}", path.display()))?;
    let value: Value = serde_json::from_str(&text)
        .map_err(|e| format!("invalid JSON in {}, not overwriting: {e}", path.display()))?;
    value.as_object().cloned().ok_or_else(|| {
        format!(
            "expected a JSON object in {}, not overwriting",
            path.display()
        )
    })
}

/// Writes the config with mode 0600 on unix (tightening an existing file too).
pub(crate) fn write_config(path: &Path, value: &Value) -> Result<(), String> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create {}: {e}", parent.display()))?;
    }
    let mut text =
        serde_json::to_string_pretty(value).map_err(|e| format!("serialize config: {e}"))?;
    text.push('\n');
    #[allow(unused_mut)]
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| format!("failed to create {}: {e}", path.display()))?;
    file.write_all(text.as_bytes())
        .and_then(|()| file.flush())
        .map_err(|e| format!("failed to write {}: {e}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| format!("failed to chmod {}: {e}", path.display()))?;
    }
    Ok(())
}
