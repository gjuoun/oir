//! Per-daemon shared per-config bundle (OIR-73 / OIR-74): skills,
//! commands, system prompt, root tool defs and hook specs built once
//! per config fingerprint and shared as Arc across sessions.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::kernel::agent;
use crate::kernel::commands::CommandSet;
use crate::kernel::config::{self, Config};
use crate::kernel::hooks::HookSpec;
use crate::kernel::llm::ToolDef;
use crate::kernel::skills::Skills;
use crate::kernel::turn;

/// One shared bundle of per-session derivations for a config fingerprint.
pub(crate) struct Bundle {
    pub(crate) skills: Arc<Skills>,
    pub(crate) commands: Arc<CommandSet>,
    pub(crate) system_prompt: Arc<str>,
    pub(crate) tool_defs: Arc<Vec<ToolDef>>,
    pub(crate) hooks: Arc<Vec<HookSpec>>,
}

impl Bundle {
    /// Build a bundle for cfg/env; `hooks` is cloned once per bundle and
    /// the process-wide worker tool defs are prewarmed here.
    pub(crate) fn build(cfg: &Config, env: &BTreeMap<String, String>) -> Arc<Bundle> {
        let skills = Arc::new(Skills::load(&cfg.skills, &cfg.cwd, env));
        let commands = Arc::new(CommandSet::load(
            config::config_dir_from(env).as_deref(),
            &cfg.cwd,
        ));
        let home = env.get("HOME").map_or_default(PathBuf::from);
        let section = skills.prompt_section(&cfg.cwd, &home);
        let _ = turn::worker_tool_defs();
        Arc::new(Bundle {
            skills,
            commands,
            system_prompt: Arc::from(agent::system_prompt_with_skills(&section)),
            tool_defs: Arc::new(agent::tool_defs()),
            hooks: Arc::new(cfg.hooks.clone()),
        })
    }
}

#[cfg(test)]
#[path = "tests/bundle.rs"]
mod tests;
