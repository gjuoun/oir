use std::path::Path;

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::hooks::hooks_value;
use super::models::parse_models;
use super::providers::parse_providers;
use super::types::{Config, ConfigError, PromptCache};
use super::values::{bool_value, nonneg_u32, string_value, subagents_value, u8_value, u32_value};
use crate::kernel::mcp;

/// Applies known keys from one config object; unknown keys are ignored.
pub(super) fn apply_json(
    cfg: &mut Config,
    path: &Path,
    obj: &Map<String, Value>,
    trusted: bool,
    env: &BTreeMap<String, String>,
) -> Result<(), ConfigError> {
    if let Some(value) = obj.get("model") {
        cfg.model = Some(string_value(path, "model", value)?);
    }
    if obj.contains_key("base_url") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "base_url".to_string(),
            message: "the `base_url` key was removed: base_url now belongs to a provider; set providers.<name>.base_url instead".to_string(),
        });
    }
    if obj.contains_key("db") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "db".to_string(),
            message: "the `db` key was removed (OIR-30): the database path now follows the \
                      config dir (<config dir>/oir.db); set OIR_CONFIG_DIR to move it"
                .to_string(),
        });
    }
    if obj.contains_key("budget_usd") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "budget_usd".to_string(),
            message: "the `budget_usd` key was removed (OIR-46): billing/budget enforcement is \
                      out of scope; token usage stays recorded in event payloads"
                .to_string(),
        });
    }
    if obj.contains_key("auto_mode") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "auto_mode".to_string(),
            message: "the `auto_mode` key was removed (OIR-46): the auto reviewer and approvals \
                      are not implemented; approvals are removed entirely (OIR-90)"
                .to_string(),
        });
    }
    if obj.contains_key("compact_threshold") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "compact_threshold".to_string(),
            message: "the `compact_threshold` key was removed (OIR-79): the compaction \
                      threshold now derives from the model's contextWindow and maxTokens"
                .to_string(),
        });
    }
    if obj.contains_key("bash_timeout_ms") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "bash_timeout_ms".to_string(),
            message: "the `bash_timeout_ms` key was removed (OIR-119): the blocking bash \
                      timeout is fixed at 30 s; use bash({command, background: true}) for \
                      long-running commands"
                .to_string(),
        });
    }
    if let Some(value) = obj.get("session") {
        cfg.session = Some(string_value(path, "session", value)?);
    }
    if let Some(value) = obj.get("continue_last") {
        cfg.continue_last = bool_value(path, "continue_last", value)?;
    }
    // Removed permission keys (OIR-90): the permission system is gone
    // (tool calls are no longer gated), so a config still carrying one of
    // these keys fails loudly instead of silently ignoring it.
    for key in [
        "permission_mode",
        "mode",
        "permissions",
        "write_roots",
        "skills",
    ] {
        if obj.contains_key(key) {
            return Err(ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: key.to_string(),
                message: format!(
                    "the `{key}` key was removed (OIR-90): tool calls are no longer gated; delete the key"
                ),
            });
        }
    }
    if obj.contains_key("max_steps") {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "max_steps".to_string(),
            message: "the `max_steps` key was removed (OIR-141): turns have no step limit; \
                      delete the key"
                .to_string(),
        });
    }
    if let Some(value) = obj.get("max_tokens") {
        cfg.max_tokens = nonneg_u32(path, "max_tokens", value)?;
    }
    if let Some(value) = obj.get("effort") {
        let s = string_value(path, "effort", value)?;
        if s.is_empty() {
            return Err(ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: "effort".to_string(),
                message: "must be a non-empty string".to_string(),
            });
        }
        cfg.effort = s;
    }
    if let Some(value) = obj.get("fast") {
        cfg.fast = match value {
            Value::Bool(b) => *b,
            Value::String(s) => match s.as_str() {
                "on" | "true" => true,
                "off" | "false" => false,
                _ => {
                    return Err(ConfigError::InvalidValue {
                        path: path.to_path_buf(),
                        key: "fast".to_string(),
                        message: format!("expected true/false or on/off/true/false, got {s:?}"),
                    });
                }
            },
            _ => {
                return Err(ConfigError::InvalidType {
                    path: path.to_path_buf(),
                    key: "fast".to_string(),
                    expected: "a boolean or string",
                });
            }
        };
    }
    if let Some(value) = obj.get("media_read") {
        cfg.media_read.extend(parse_media_read(path, value)?);
    }
    if let Some(value) = obj.get("prompt_cache") {
        let s = string_value(path, "prompt_cache", value)?;
        cfg.prompt_cache = PromptCache::parse(&s).ok_or_else(|| ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "prompt_cache".to_string(),
            message: format!("prompt_cache must be 5m, 1h or off (got {s:?})"),
        })?;
    }
    if let Some(value) = obj.get("providers") {
        cfg.providers.extend(parse_providers(path, value)?);
    }
    if let Some(value) = obj.get("models") {
        cfg.models.extend(parse_models(path, value)?);
    }
    if let Some(value) = obj.get("mcp") {
        let servers =
            mcp::parse_mcp_value(value, env).map_err(|message| ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: "mcp".to_string(),
                message,
            })?;
        cfg.mcp_servers.extend(servers);
    }
    if let Some(value) = obj.get("subagents") {
        cfg.subagents = subagents_value(path, value)?;
    }
    if let Some(value) = obj.get("subagent_max_parallel") {
        cfg.subagent_max_parallel = u32_value(path, "subagent_max_parallel", value, 1)?;
    }
    if let Some(value) = obj.get("peer_max_parallel") {
        cfg.peer_max_parallel = u32_value(path, "peer_max_parallel", value, 1)?;
    }
    if let Some(value) = obj.get("subagent_max_depth") {
        cfg.subagent_max_depth = u8_value(path, "subagent_max_depth", value)?;
    }
    if let Some(value) = obj.get("hooks") {
        cfg.hooks.extend(hooks_value(path, value, trusted)?);
    }
    if !trusted
        && (obj.contains_key("append_system_prompt")
            || obj.contains_key("append_system_prompt_file"))
    {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "append_system_prompt".to_string(),
            message: "only allowed in the user config layer (an untrusted project config \
                      cannot inject system prompt text)"
                .to_string(),
        });
    }
    if let Some(text) = append_system_prompt_value(path, obj)? {
        cfg.append_system_prompt = Some(text);
    }
    Ok(())
}

/// Parses the `media_read` per-kind map (OIR-108): kind -> model id.
/// Today only the `image` kind exists; unknown kinds are a config error.
fn parse_media_read(path: &Path, value: &Value) -> Result<BTreeMap<String, String>, ConfigError> {
    let Some(obj) = value.as_object() else {
        return Err(ConfigError::InvalidType {
            path: path.to_path_buf(),
            key: "media_read".to_string(),
            expected: "an object of kind -> model id",
        });
    };
    let mut out = BTreeMap::new();
    for (kind, value) in obj {
        if kind != "image" {
            return Err(ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: format!("media_read.{kind}"),
                message: format!(
                    "unsupported media kind {kind:?}: media_read supports images only"
                ),
            });
        }
        let id = string_value(path, "media_read.image", value)?;
        if id.trim().is_empty() {
            return Err(ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: "media_read.image".to_string(),
                message: "must be a non-empty model id".to_string(),
            });
        }
        out.insert(kind.clone(), id);
    }
    Ok(out)
}

/// Parses the `append_system_prompt` pair: inline text, or a file path
/// resolved against the config file's own directory (absolute as-is) and
/// read verbatim. Exactly one key per config object; an unreadable file is
/// a config error naming the file. An empty result leaves the key unset.
fn append_system_prompt_value(
    path: &Path,
    obj: &Map<String, Value>,
) -> Result<Option<String>, ConfigError> {
    let inline = obj.get("append_system_prompt");
    let file = obj.get("append_system_prompt_file");
    if inline.is_some() && file.is_some() {
        return Err(ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "append_system_prompt".to_string(),
            message: "set either `append_system_prompt` or `append_system_prompt_file`, not both"
                .to_string(),
        });
    }
    let text = if let Some(value) = inline {
        string_value(path, "append_system_prompt", value)?
    } else if let Some(value) = file {
        let raw = string_value(path, "append_system_prompt_file", value)?;
        if raw.is_empty() {
            return Err(ConfigError::InvalidValue {
                path: path.to_path_buf(),
                key: "append_system_prompt_file".to_string(),
                message: "must be a non-empty path".to_string(),
            });
        }
        let raw_path = Path::new(&raw);
        let file_path = if raw_path.is_absolute() {
            raw_path.to_path_buf()
        } else {
            path.parent().unwrap_or(Path::new(".")).join(raw_path)
        };
        std::fs::read_to_string(&file_path).map_err(|source| ConfigError::InvalidValue {
            path: path.to_path_buf(),
            key: "append_system_prompt_file".to_string(),
            message: format!("failed to read {}: {source}", file_path.display()),
        })?
    } else {
        return Ok(None);
    };
    Ok(Some(text).filter(|t| !t.is_empty()))
}
