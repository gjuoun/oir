//! Configuration loading + precedence (owner: OIR-12 / M1-T1).
//!
//! Public API:
//! - `Config` — resolved runtime configuration (cwd, model, base_url, db, mode,
//!   session, continue_last).
//! - `CliOverrides` — CLI flags mapped into optional config overrides.
//! - `ConfigError` — human-readable configuration error naming the file/key.
//! - `load(cwd, cli) -> Result<Config, ConfigError>` — reads process env and
//!   resolves defaults → user config → project config → projects.json entry →
//!   `OIR_*` env vars → CLI flags.
//!
//! The user config dir is `OIR_CONFIG_DIR` when set (non-empty), else
//! `$XDG_CONFIG_HOME/oir`, else `$HOME/.config/oir`. `config.json`,
//! `projects.json`, and `oir.db` all live in that one dir (OIR-30);
//! `<cwd>/.oir/config.json` stays the project layer.
//!
//! M1 default permission mode is `Ask` (per plan answers Q5; oi's `auto`
//! default is deferred to M2 when the reviewer lands).

mod apply;
mod hooks;
mod load;
mod skills;
#[cfg(test)]
mod tests;
mod types;
mod values;

pub use load::{config_dir_from, load};
pub use types::{
    CliOverrides, Config, ConfigError, PromptCache, SkillRoot, SkillsConfig, Subagents,
};
