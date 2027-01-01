use std::path::Path;

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use super::hooks::hooks_value;
use super::models::parse_models;
use super::providers::parse_providers;
use super::resolve_value::resolved_string_value;
use super::types::{Config, ConfigError};
use super::values::{
    bool_value, nonneg_u32, on_off_value, string_value, subagents_value, u32_value,
};
use crate::kernel::mcp;

const REMOVED_BASE_URL: &str = "the `base_url` key was removed: base_url now belongs to a provider; set providers.<name>.base_url instead";
const REMOVED_PROMPT_CACHE: &str = "the `prompt_cache` key was removed: delete the key; long retention is the runtime env PI_CACHE_RETENTION=long, and prompt_cache_key is controlled per model by compat.promptCacheKeyMode";
const REMOVED_MAX_DEPTH: &str =
    "the `subagent_max_depth` key was removed (OIR-175): subagents cannot nest";

/// A removed-key error naming `key` in the file at `path`.
fn removed(path: &Path, key: &str, message: impl Into<String>) -> ConfigError {
    ConfigError::invalid_value(path, key, message)
}

/// Fails when `obj` still carries the removed key `key`.
fn reject_removed(
    path: &Path,
    obj: &Map<String, Value>,
    key: &str,
    message: &str,
) -> Result<(), ConfigError> {
    if obj.contains_key(key) {
        return Err(removed(path, key, message));
    }
    Ok(())
}

/// Applies known keys from one config object; unknown keys are ignored.
pub(super) fn apply_json(
    cfg: &mut Config,
    path: &Path,
    obj: &Map<String, Value>,
    trusted: bool,
    env: &BTreeMap<String, String>,
) -> Result<(), ConfigError> {
    if let Some(value) = obj.get("model") {
        cfg.model = Some(resolved_string_value(path, "model", value, env)?);
    }
    reject_removed(path, obj, "base_url", REMOVED_BASE_URL)?;
    if obj.contains_key("db") {
        return Err(removed(
            path,
            "db",
            "the `db` key was removed (OIR-30): the database path now follows the config dir (<config dir>/oir.db); set OIR_CONFIG_DIR to move it",
        ));
    }
    if obj.contains_key("budget_usd") {
        return Err(removed(
            path,
            "budget_usd",
            "the `budget_usd` key was removed (OIR-46): billing/budget enforcement is out of scope; token usage stays recorded in event payloads",
        ));
    }
    if obj.contains_key("auto_mode") {
        return Err(removed(
            path,
            "auto_mode",
            "the `auto_mode` key was removed (OIR-46): the auto reviewer and approvals are not implemented; approvals are removed entirely (OIR-90)",
        ));
    }
    if obj.contains_key("compact_threshold") {
        return Err(removed(
            path,
            "compact_threshold",
            "the `compact_threshold` key was removed (OIR-79): the compaction threshold now derives from the model's contextWindow and maxTokens",
        ));
    }
    if obj.contains_key("bash_timeout_ms") {
        return Err(removed(
            path,
            "bash_timeout_ms",
            "the `bash_timeout_ms` key was removed (OIR-119): the blocking bash timeout is fixed at 30 s; use bash({command, background: true}) for long-running commands",
        ));
    }
    if let Some(value) = obj.get("session") {
        cfg.session = Some(resolved_string_value(path, "session", value, env)?);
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
            return Err(removed(
                path,
                key,
                format!(
                    "the `{key}` key was removed (OIR-90): tool calls are no longer gated; delete the key"
                ),
            ));
        }
    }
    if obj.contains_key("max_steps") {
        return Err(removed(
            path,
            "max_steps",
            "the `max_steps` key was removed (OIR-141): turns have no step limit; delete the key",
        ));
    }
    if let Some(value) = obj.get("max_tokens") {
        cfg.max_tokens = nonneg_u32(path, "max_tokens", value)?;
    }
    if let Some(value) = obj.get("effort") {
        let s = resolved_string_value(path, "effort", value, env)?;
        if s.is_empty() {
            return Err(removed(path, "effort", "must be a non-empty string"));
        }
        cfg.effort = s;
    }
    if let Some(value) = obj.get("fast") {
        cfg.fast = on_off_value(path, "fast", value)?;
    }
    if let Some(value) = obj.get("media_read") {
        cfg.media_read.extend(parse_media_read(path, value)?);
    }
    reject_removed(path, obj, "prompt_cache", REMOVED_PROMPT_CACHE)?;
    if let Some(value) = obj.get("providers") {
        cfg.providers.extend(parse_providers(path, value, env)?);
    }
    if let Some(value) = obj.get("models") {
        cfg.models.extend(parse_models(path, value)?);
    }
    if let Some(value) = obj.get("mcp") {
        let servers = mcp::parse_mcp_value(value, env)
            .map_err(|message| ConfigError::invalid_value(path, "mcp", message))?;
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
    reject_removed(path, obj, "subagent_max_depth", REMOVED_MAX_DEPTH)?;
    if let Some(value) = obj.get("hooks") {
        cfg.hooks.extend(hooks_value(path, value)?);
    }
    if !trusted
        && (obj.contains_key("append_system_prompt")
            || obj.contains_key("append_system_prompt_file"))
    {
        return Err(removed(
            path,
            "append_system_prompt",
            "only allowed in the user config layer (an untrusted project config cannot inject system prompt text)",
        ));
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
        return Err(ConfigError::invalid_type(
            path,
            "media_read",
            "an object of kind -> model id",
        ));
    };
    let mut out = BTreeMap::new();
    for (kind, value) in obj {
        if kind != "image" {
            return Err(removed(
                path,
                &format!("media_read.{kind}"),
                format!("unsupported media kind {kind:?}: media_read supports images only"),
            ));
        }
        let id = string_value(path, "media_read.image", value)?;
        if id.trim().is_empty() {
            return Err(removed(
                path,
                "media_read.image",
                "must be a non-empty model id",
            ));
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
        return Err(removed(
            path,
            "append_system_prompt",
            "set either `append_system_prompt` or `append_system_prompt_file`, not both",
        ));
    }
    let text = if let Some(value) = inline {
        string_value(path, "append_system_prompt", value)?
    } else if let Some(value) = file {
        let raw = string_value(path, "append_system_prompt_file", value)?;
        if raw.is_empty() {
            return Err(removed(
                path,
                "append_system_prompt_file",
                "must be a non-empty path",
            ));
        }
        let raw_path = Path::new(&raw);
        let file_path = if raw_path.is_absolute() {
            raw_path.to_path_buf()
        } else {
            path.parent().unwrap_or(Path::new(".")).join(raw_path)
        };
        std::fs::read_to_string(&file_path).map_err(|source| {
            removed(
                path,
                "append_system_prompt_file",
                format!("failed to read {}: {source}", file_path.display()),
            )
        })?
    } else {
        return Ok(None);
    };
    Ok(Some(text).filter(|t| !t.is_empty()))
}
