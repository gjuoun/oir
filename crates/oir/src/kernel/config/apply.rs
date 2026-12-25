use std::path::{Component, Path, PathBuf};

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::hooks::hooks_value;
use super::models::parse_models;
use super::providers::parse_providers;
use super::skills::apply_skills;
use super::types::{Config, ConfigError, PromptCache};
use super::values::{
    bool_value, mode_value, nonneg_u32, string_list, string_value, subagents_value, u8_value,
    u32_value,
};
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
                      are not implemented; use `permissions` rules instead"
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
    if let Some(value) = obj.get("session") {
        cfg.session = Some(string_value(path, "session", value)?);
    }
    if let Some(value) = obj.get("continue_last") {
        cfg.continue_last = bool_value(path, "continue_last", value)?;
    }
    // `mode` is an alias; `permission_mode` is primary and wins if both are set.
    if let Some(value) = obj.get("mode") {
        cfg.mode = mode_value(path, "mode", value)?;
    }
    if let Some(value) = obj.get("permission_mode") {
        cfg.mode = mode_value(path, "permission_mode", value)?;
    }
    if let Some(value) = obj.get("max_steps") {
        cfg.max_steps = nonneg_u32(path, "max_steps", value)?;
    }
    if let Some(value) = obj.get("max_tokens") {
        cfg.max_tokens = nonneg_u32(path, "max_tokens", value)?;
    }
    if let Some(value) = obj.get("bash_timeout_ms") {
        cfg.bash_timeout_ms = nonneg_u32(path, "bash_timeout_ms", value)?;
    }
    if let Some(value) = obj.get("write_roots") {
        cfg.write_roots = string_list(path, "write_roots", value)?
            .into_iter()
            .map(PathBuf::from)
            .collect();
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
    if let Some(value) = obj.get("subagent_max_depth") {
        cfg.subagent_max_depth = u8_value(path, "subagent_max_depth", value)?;
    }
    if let Some(value) = obj.get("hooks") {
        cfg.hooks.extend(hooks_value(path, value, trusted)?);
    }
    if let Some(value) = obj.get("skills") {
        apply_skills(cfg, path, value, trusted)?;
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

/// Lexical check (oi isProjectSubpath): relative path resolving inside cwd.
pub(super) fn is_project_subpath(cwd: &Path, raw: &str) -> bool {
    if cwd.as_os_str().is_empty() || raw.is_empty() {
        return false;
    }
    let raw_path = Path::new(raw);
    if raw_path.is_absolute() || raw == "~" || raw.starts_with("~/") || raw.starts_with("~\\") {
        return false;
    }
    let mut parts: Vec<std::ffi::OsString> = Vec::new();
    for comp in cwd.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_os_string()),
            Component::RootDir => parts.push(std::ffi::OsString::from("/")),
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Prefix(p) => parts.push(p.as_os_str().to_os_string()),
        }
    }
    let base_len = parts.len();
    for comp in raw_path.components() {
        match comp {
            Component::Normal(s) => parts.push(s.to_os_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                if parts.len() <= base_len {
                    return false;
                }
                parts.pop();
            }
            _ => return false,
        }
    }
    parts.len() >= base_len
}
