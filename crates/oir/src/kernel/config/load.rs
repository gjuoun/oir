use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value};

use super::apply::apply_json;
use super::types::{CliOverrides, Config, ConfigError, PromptCache, Subagents};

/// Loads configuration from the current process environment.
pub fn load(cwd: &Path, cli: &CliOverrides) -> Result<Config, ConfigError> {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    load_with(cwd, cli, &env)
}

/// Loads configuration against an explicit environment map (daemon seam).
pub fn load_with(
    cwd: &Path,
    cli: &CliOverrides,
    env: &BTreeMap<String, String>,
) -> Result<Config, ConfigError> {
    let mut cfg = load_base(cwd, env)?;
    apply_cli(&mut cfg, cli);
    Ok(cfg)
}

/// Loads only the file layers (defaults → user config → project config)
/// without CLI flag overrides. Cached by the daemon per config fingerprint.
pub fn load_base(cwd: &Path, env: &BTreeMap<String, String>) -> Result<Config, ConfigError> {
    let user_config_dir = config_dir(env)?;
    let db = user_config_dir.as_deref().map_or_else(
        || PathBuf::from("oir").join("oir.db"),
        |dir| dir.join("oir.db"),
    );
    let mut cfg = Config {
        cwd: cwd.to_path_buf(),
        model: None,
        db,
        session: None,
        continue_last: false,
        max_tokens: 0,
        effort: "high".to_owned(),
        fast: false,
        interactive: false,
        output_format: "text".to_owned(),
        providers: BTreeMap::new(),
        models: BTreeMap::new(),
        prompt_cache: PromptCache::FiveMinutes,
        media_read: BTreeMap::new(),
        subagents: Subagents::On,
        subagent_max_parallel: 20,
        subagent_max_depth: 1,
        subagent_templates: Arc::new(crate::kernel::subagent::default_templates()),
        peer_templates: Arc::new(Vec::new()),
        peer_errors: Arc::new(Vec::new()),
        peer_max_parallel: 4,
        mcp_servers: Vec::new(),
        hooks: Vec::new(),
        append_system_prompt: None,
        experimental_layerfs: false,
    };

    // 1. User config: <config dir>/config.json.
    if let Some(dir) = &user_config_dir {
        let path = dir.join("config.json");
        if let Some(value) = read_json(&path)? {
            apply_json(&mut cfg, &path, as_object(&path, &value)?, true, env)?;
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
            env,
        )?;
    }

    // Every configured model's provider must exist (checked after all
    // layers merge, so a project model may use a user-layer provider).
    validate_model_providers(&cfg, user_config_dir.as_ref(), cwd)?;

    // Sub-agent templates: built-in worker (always present) plus
    // <config dir>/agents/*.md and <cwd>/.oir/agents/*.md.
    cfg.subagent_templates = Arc::new(crate::kernel::subagent::load_templates(
        user_config_dir
            .as_deref()
            .map(|d| d.join("agents"))
            .as_deref(),
        &cwd.join(".oir").join("agents"),
    ));

    // Peer templates: <config dir>/peers/*.md (config_dir_from drops
    // the config_home tail via user_config_dir, mirroring agents)
    // plus <cwd>/.oir/peers/*.md. Parse errors are collected onto
    // cfg.peer_errors, never fatal to the load.
    let peers = crate::kernel::peer::load_peer_templates(
        user_config_dir
            .as_deref()
            .map(|d| d.join("peers"))
            .as_deref(),
        &cwd.join(".oir").join("peers"),
    );
    cfg.peer_templates = Arc::new(peers.templates);
    cfg.peer_errors = Arc::new(peers.errors);

    Ok(cfg)
}

/// Applies CLI flag overrides on top of a file-layer config (cloned).
pub fn apply_overrides(base: &Config, cli: &CliOverrides) -> Config {
    let mut cfg = base.clone();
    apply_cli(&mut cfg, cli);
    cfg
}

fn apply_cli(cfg: &mut Config, cli: &CliOverrides) {
    if let Some(model) = &cli.model {
        cfg.model = Some(model.clone());
    }
    if let Some(session) = &cli.session {
        cfg.session = Some(session.clone());
    }
    if cli.continue_last {
        cfg.continue_last = true;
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
    if cli.interactive {
        cfg.interactive = true;
    }
}

fn validate_model_providers(
    cfg: &Config,
    user_config_dir: Option<&PathBuf>,
    cwd: &Path,
) -> Result<(), ConfigError> {
    let path = user_config_dir.map_or_else(
        || cwd.join(".oir").join("config.json"),
        |dir| dir.join("config.json"),
    );
    for (id, model) in &cfg.models {
        if !cfg.providers.contains_key(&model.provider) {
            return Err(ConfigError::InvalidValue {
                path: path.clone(),
                key: format!("models.{id}.provider"),
                message: format!(
                    "model {id} references unknown provider {:?} (not defined in providers)",
                    model.provider
                ),
            });
        }
    }
    Ok(())
}

fn config_home(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    match env_non_empty(env, "XDG_CONFIG_HOME") {
        Some(v) => Some(PathBuf::from(v)),
        None => env_non_empty(env, "HOME").map(|home| PathBuf::from(home).join(".config")),
    }
}

/// Resolves the oir config dir from an explicit env map (OIR-30):
/// OIR_CONFIG_DIR wins, else $XDG_CONFIG_HOME/oir, else
/// $HOME/.config/oir. None when nothing is set. Existence is checked
/// by config_dir on the config-load path; dispatch reuses this seam.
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
