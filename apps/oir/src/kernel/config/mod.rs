//! Configuration loading + precedence (owner: OIR-12 / M1-T1).
//!
//! Public API:
//! - `Config` — resolved runtime configuration (cwd, model, db, mode, providers, models,
//!   session, continue_last).
//! - `CliOverrides` — CLI flags mapped into optional config overrides.
//! - `ConfigError` — human-readable configuration error naming the file/key.
//! - `load(cwd, cli) -> Result<Config, ConfigError>` — reads process env and
//!   resolves defaults → user config → project config →
//!   CLI flags.
//!
//! The user config dir is `OIR_CONFIG_DIR` when set (non-empty), else
//! `$HOME/.oir/profile/<profile>` (profile from `--profile` /
//! `$OIR_PROFILE`, default `default`; `oir-` preset prefix stripped),
//! else `$XDG_CONFIG_HOME/oir` when `HOME` is unset. On first
//! config load of the default profile, a legacy `~/.config/oir` (or
//! `$XDG_CONFIG_HOME/oir`) migrates into `~/.oir/profile/default`
//! (pure lookups via `config_dir_from` never migrate).
//! `config.json`,
//! `oir.db` lives in that one dir (OIR-30); providers/models merge key-by-key and the mcp key accumulates across layers;
//! `<cwd>/.oir/config.json` stays the project layer.
//!
//! M1 default permission mode is `Ask` (per plan answers Q5; oi's `auto`
//! default is deferred to M2 when the reviewer lands).

mod apply;
mod hooks;
mod load;
mod models;
mod profile;
pub(crate) mod providers;
pub(crate) mod resolve;
mod resolve_value;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/config/tests/mod.rs"]
mod tests;
mod types;
mod values;

pub use load::{
    apply_overrides, config_dir_for_profile, config_dir_from, effective_env, load, load_base,
    load_with,
};
pub use profile::{DEFAULT_PROFILE, legacy_migration_pending, normalize_profile, profile_from_env};
pub use providers::{ModelConfig, ProviderConfig};
pub(crate) use resolve_value::resolve_config_value;
pub use types::{CacheRetention, CliOverrides, Config, ConfigError, Subagents};
