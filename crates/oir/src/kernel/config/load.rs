use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::kernel::context;
use crate::kernel::mcp::{self, McpServerConfig};
use crate::kernel::types::PermissionMode;

use super::apply::apply_json;
use super::types::{CliOverrides, Config, ConfigError, PromptCache, SkillsConfig, Subagents};

/// Loads configuration from the current process environment.
pub fn load(cwd: &Path, cli: &CliOverrides) -> Result<Config, ConfigError> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    load_with(cwd, cli, &env)
}

/// Loads configuration against an explicit environment map (testable seam).
pub(super) fn load_with(
    cwd: &Path,
    cli: &CliOverrides,
    env: &BTreeMap<String, String>,
) -> Result<Config, ConfigError> {
    let user_config_dir = config_dir(env)?;
    let db = user_config_dir.as_deref().map_or_else(
        || PathBuf::from("oir").join("oir.db"),
        |dir| dir.join("oir.db"),
    );
    let mut cfg = Config {
        cwd: cwd.to_path_buf(),
        model: None,
        base_url: None,
        db,
        mode: PermissionMode::Ask,
        session: None,
        continue_last: false,
        max_steps: 200,
        max_tokens: 0,
        compact_threshold: context::DEFAULT_COMPACT_THRESHOLD_TOKENS,
        bash_timeout_ms: 120_000,
        write_roots: Vec::new(),
        effort: "high".to_owned(),
        fast: false,
        no_save: false,
        output_format: "text".to_owned(),
        providers: None,
        prompt_cache: PromptCache::FiveMinutes,
        subagents: Subagents::On,
        subagent_max_parallel: 6,
        subagent_max_depth: 1,
        mcp_servers: Vec::new(),
        hooks: Vec::new(),
        skills: SkillsConfig::default(),
    };

    // 1. User config: <config dir>/config.json.
    if let Some(dir) = &user_config_dir {
        let path = dir.join("config.json");
        if let Some(value) = read_json(&path)? {
            apply_json(&mut cfg, &path, as_object(&path, &value)?, true)?;
        }
    }

    // 2. Project config: <cwd>/.oir/config.json.
    let project_path = cwd.join(".oir").join("config.json");
    if let Some(value) = read_json(&project_path)? {
        apply_json(
            &mut cfg,
            &project_path,
            as_object(&project_path, &value)?,
            false,
        )?;
    }

    // 3. User projects.json entry keyed by the cwd string.
    if let Some(dir) = &user_config_dir {
        let path = dir.join("projects.json");
        if let Some(value) = read_json(&path)? {
            let root = as_object(&path, &value)?;
            let cwd_key = cwd.to_string_lossy().into_owned();
            if let Some(entry) = root.get(&cwd_key) {
                let entry_obj = entry.as_object().ok_or_else(|| ConfigError::InvalidType {
                    path: path.clone(),
                    key: cwd_key.clone(),
                    expected: "an object",
                })?;
                apply_json(&mut cfg, &path, entry_obj, true)?;
            }
        }
    }

    // MCP servers: <config dir>/mcp.json then <cwd>/.oir/mcp.json (oi parity).
    if let Some(dir) = &user_config_dir {
        cfg.mcp_servers
            .extend(load_mcp_file(&dir.join("mcp.json"), env)?);
    }
    cfg.mcp_servers
        .extend(load_mcp_file(&cwd.join(".oir").join("mcp.json"), env)?);

    // 4. Environment variables (non-empty values only).
    if let Some(v) = env_non_empty(env, "OIR_MODEL") {
        cfg.model = Some(v.to_string());
    }
    if let Some(v) = env_non_empty(env, "OIR_BASE_URL") {
        cfg.base_url = Some(v.to_string());
    }
    if let Some(v) = env_non_empty(env, "OIR_PERMISSION_MODE") {
        cfg.mode = PermissionMode::parse(v).ok_or_else(|| ConfigError::InvalidValue {
            path: PathBuf::from("environment"),
            key: "OIR_PERMISSION_MODE".to_string(),
            message: format!(
                "unknown permission mode {v:?} (expected ask, auto, yolo, or read-only)"
            ),
        })?;
    }

    // 5. CLI flags.
    if let Some(model) = &cli.model {
        cfg.model = Some(model.clone());
    }
    if let Some(session) = &cli.session {
        cfg.session = Some(session.clone());
    }
    if cli.continue_last {
        cfg.continue_last = true;
    }
    if let Some(mode) = cli.mode {
        cfg.mode = mode;
    }
    if let Some(effort) = &cli.effort {
        cfg.effort = effort.clone();
    }
    if cli.fast {
        cfg.fast = true;
    }
    if let Some(output_format) = &cli.output_format {
        cfg.output_format = output_format.clone();
    }
    if cli.no_save {
        cfg.no_save = true;
        cfg.db = PathBuf::from(":memory:");
    }

    Ok(cfg)
}

/// Reads one mcp.json file into server configs; missing file = no servers.
fn load_mcp_file(
    path: &Path,
    env: &BTreeMap<String, String>,
) -> Result<Vec<McpServerConfig>, ConfigError> {
    let Some(value) = read_json(path)? else {
        return Ok(Vec::new());
    };
    mcp::parse_mcp_value(&value, env).map_err(|message| ConfigError::InvalidValue {
        path: path.to_path_buf(),
        key: "mcp".to_string(),
        message,
    })
}

fn config_home(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    match env_non_empty(env, "XDG_CONFIG_HOME") {
        Some(v) => Some(PathBuf::from(v)),
        None => env_non_empty(env, "HOME").map(|home| PathBuf::from(home).join(".config")),
    }
}

/// Resolves the oir config dir from an explicit env map (OIR-30):
/// `OIR_CONFIG_DIR` wins, else `$XDG_CONFIG_HOME/oir`, else
/// `$HOME/.config/oir`. `None` when nothing is set. Existence is checked
/// by `config_dir` on the config-load path; dispatch reuses this seam.
pub fn config_dir_from(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    if let Some(v) = env_non_empty(env, "OIR_CONFIG_DIR") {
        return Some(PathBuf::from(v));
    }
    config_home(env).map(|dir| dir.join("oir"))
}

fn config_dir(env: &BTreeMap<String, String>) -> Result<Option<PathBuf>, ConfigError> {
    if let Some(v) = env_non_empty(env, "OIR_CONFIG_DIR") {
        let dir = PathBuf::from(v);
        if !dir.is_dir() {
            return Err(ConfigError::InvalidValue {
                path: PathBuf::from("environment"),
                key: "OIR_CONFIG_DIR".to_string(),
                message: format!("config directory {} does not exist", dir.display()),
            });
        }
        return Ok(Some(dir));
    }
    Ok(config_home(env).map(|dir| dir.join("oir")))
}

fn env_non_empty<'a>(env: &'a BTreeMap<String, String>, key: &str) -> Option<&'a str> {
    env.get(key).map(String::as_str).filter(|v| !v.is_empty())
}

/// Reads a JSON file; a missing file is not an error.
fn read_json(path: &Path) -> Result<Option<Value>, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => {
            return Err(ConfigError::Read {
                path: path.to_path_buf(),
                source: err,
            });
        }
    };
    let value: Value = serde_json::from_str(&text).map_err(|err| ConfigError::InvalidJson {
        path: path.to_path_buf(),
        message: err.to_string(),
    })?;
    Ok(Some(value))
}

fn as_object<'a>(path: &Path, value: &'a Value) -> Result<&'a Map<String, Value>, ConfigError> {
    value.as_object().ok_or_else(|| ConfigError::InvalidJson {
        path: path.to_path_buf(),
        message: "expected a JSON object".to_string(),
    })
}
