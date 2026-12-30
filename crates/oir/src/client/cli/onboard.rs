//! First-run config helpers: `oir init` writes a placeholder template
//! config, and a turn run with nothing configured prints guidance
//! pointing at `oir init` and the config docs.

use std::collections::BTreeMap;
use std::path::PathBuf;

use super::args::Cli;
use crate::kernel::catalog::Credential;
use crate::kernel::config::{Config, config_dir_for_profile, config_dir_from};

pub(super) use config::{build_config, read_existing, write_config};
pub(super) use defaults::{CONFIG_DOCS_URL, guidance, write_template};

mod config;
mod defaults;

/// Values merged into the config by `oir init`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Answers {
    pub(super) api: String,
    pub(super) provider: String,
    pub(super) base_url: String,
    pub(super) credential: Credential,
    pub(super) models: Vec<String>,
}

/// True when no provider and no model is configured (either layer).
pub(super) fn needs_onboarding(cfg: &Config) -> bool {
    cfg.providers.is_empty() && cfg.models.is_empty()
}

/// True when this invocation will run a turn (and therefore needs a model).
pub(super) fn will_run_turn(cli: &Cli) -> bool {
    let has_prompt = cli.prompt.is_some() || cli.prompt_file.is_some();
    match &cli.command {
        // Default interactive always enters the loop; print mode only
        // runs a turn when a prompt is present.
        None => !cli.print || has_prompt,
        Some(_) => false,
    }
}

/// `<config dir>/config.json` for the effective profile, resolved
/// from an env map: an explicit profile (CLI `--profile` folded in by
/// the caller, or the loaded config's effective profile) wins over
/// `$OIR_PROFILE` via `config_dir_for_profile` (which strips the
/// `oir-` preset prefix); `OIR_CONFIG_DIR` still wins over both.
pub(super) fn config_path_for(
    env: &BTreeMap<String, String>,
    profile: Option<&str>,
) -> Option<PathBuf> {
    let dir = match profile {
        Some(profile) => config_dir_for_profile(env, profile),
        None => config_dir_from(env),
    };
    dir.map(|dir| dir.join("config.json"))
}
