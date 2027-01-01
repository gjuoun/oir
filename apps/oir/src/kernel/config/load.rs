use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Map, Value};

use super::apply::apply_json;
use super::profile::{
    DEFAULT_PROFILE, home_of, legacy_config_dir, migrate_legacy_if_needed, profile_from_env,
    profile_root,
};
use super::types::{CacheRetention, CliOverrides, Config, ConfigError, Subagents};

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
    let effective;
    let effective_ref = if cli.profile.is_some() {
        effective = effective_env(env, cli.profile.as_deref())?;
        &effective
    } else {
        env
    };
    let mut cfg = load_base(cwd, effective_ref, true)?;
    apply_cli(&mut cfg, cli);
    Ok(cfg)
}

/// Env map with the CLI `--profile` folded into `OIR_PROFILE` so the
/// file-layer load resolves the same config root.
pub fn effective_env(
    env: &BTreeMap<String, String>,
    profile: Option<&str>,
) -> Result<BTreeMap<String, String>, ConfigError> {
    let Some(raw) = profile else {
        return Ok(env.clone());
    };
    let normalized = super::profile::normalize_profile(raw).map_err(profile_error)?;
    let mut effective = env.clone();
    effective.insert("OIR_PROFILE".to_string(), normalized);
    Ok(effective)
}

fn profile_error(message: String) -> ConfigError {
    ConfigError::invalid_value(&PathBuf::from("environment"), "profile", message)
}

/// File layers only (no CLI overrides); `migrate` runs legacy migration.
pub fn load_base(
    cwd: &Path,
    env: &BTreeMap<String, String>,
    migrate: bool,
) -> Result<Config, ConfigError> {
    let profile = profile_from_env(env, None).map_err(profile_error)?;
    let user_config_dir = config_dir(env, &profile, migrate)?;
    let db = user_config_dir.as_deref().map_or_else(
        || PathBuf::from("oir").join("oir.db"),
        |dir| dir.join("oir.db"),
    );
    let mut cfg = Config {
        cwd: cwd.to_path_buf(),
        profile,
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
        cache_retention: CacheRetention::from_env_map(env),
        media_read: BTreeMap::new(),
        subagents: Subagents::On,
        subagent_max_parallel: 20,
        subagent_templates: Arc::new(crate::kernel::subagent::default_templates()),
        peer_templates: Arc::new(Vec::new()),
        peer_errors: Arc::new(Vec::new()),
        peer_max_parallel: 10,
        mcp_servers: Vec::new(),
        hooks: Vec::new(),
        append_system_prompt: None,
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
    if let Some(profile) = &cli.profile {
        cfg.profile =
            super::profile::normalize_profile(profile).unwrap_or_else(|_| profile.clone());
    }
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
            return Err(ConfigError::invalid_value(
                &path,
                format!("models.{id}.provider"),
                format!(
                    "model {id} references unknown provider {:?} (not defined in providers)",
                    model.provider
                ),
            ));
        }
    }
    Ok(())
}

/// Resolves the config dir for one profile from an env map (OIR-191):
/// `OIR_CONFIG_DIR` wins (checked for existence by `config_dir` on the
/// load path), else `$HOME/.oir/profile/<profile>`, else — only when
/// `HOME` is unset — `$XDG_CONFIG_HOME/oir`. This lookup is pure: it
/// never touches the filesystem, so dispatch seams (daemon paths,
/// transcripts, prompt context) cannot mutate a real `$HOME` from
/// tests. Legacy migration happens only on the config-load path
/// (`config_dir`), on first load of the default profile.
pub fn config_dir_from(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    let profile = profile_from_env(env, None).unwrap_or_else(|_| DEFAULT_PROFILE.to_owned());
    resolve_config_dir(env, &profile)
}

/// Config dir for an explicit profile (CLI `--profile` seam). Pure.
pub fn config_dir_for_profile(env: &BTreeMap<String, String>, profile: &str) -> Option<PathBuf> {
    let profile =
        super::profile::normalize_profile(profile).unwrap_or_else(|_| DEFAULT_PROFILE.to_owned());
    resolve_config_dir(env, &profile)
}

pub(super) fn resolve_config_dir(env: &BTreeMap<String, String>, profile: &str) -> Option<PathBuf> {
    if let Some(v) = env_non_empty(env, "OIR_CONFIG_DIR") {
        return Some(PathBuf::from(v));
    }
    let Some(home) = home_of(env) else {
        return legacy_config_dir(env);
    };
    Some(profile_root(&home, profile))
}

fn config_dir(
    env: &BTreeMap<String, String>,
    profile: &str,
    migrate: bool,
) -> Result<Option<PathBuf>, ConfigError> {
    if let Some(v) = env_non_empty(env, "OIR_CONFIG_DIR") {
        let dir = PathBuf::from(v);
        if !dir.is_dir() {
            return Err(ConfigError::invalid_value(
                &PathBuf::from("environment"),
                "OIR_CONFIG_DIR",
                format!("config directory {} does not exist", dir.display()),
            ));
        }
        return Ok(Some(dir));
    }
    Ok(resolve_config_dir(env, profile).map(|dir| {
        if migrate {
            migrate_legacy_if_needed(env, profile, &dir)
        } else {
            dir
        }
    }))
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
