//! Per-daemon shared per-config bundle (OIR-73 / OIR-74): skills,
//! commands, system prompt, root tool defs and hook specs built once
//! per config fingerprint and shared as Arc across sessions.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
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
    /// Base system prompt (preamble + skills); what children inherit.
    pub(crate) system_prompt: Arc<str>,
    /// Config `append_system_prompt`, root turns only.
    pub(crate) append_system_prompt: Option<Arc<str>>,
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
            append_system_prompt: cfg.append_system_prompt.as_deref().map(Arc::from),
            tool_defs: Arc::new(agent::tool_defs()),
            hooks: Arc::new(cfg.hooks.clone()),
        })
    }
}

/// Adds the metadata fingerprint of the `append_system_prompt_file` target
/// a config.json names (resolved like the loader: relative to the config
/// file's directory) so an edited append file rebuilds the cached
/// Config/Bundle exactly like an edited config.json. No such key: no-op.
pub(super) fn append_file_fp(config_path: &Path, fp: &mut String) {
    let Ok(text) = std::fs::read_to_string(config_path) else {
        return;
    };
    let Ok(serde_json::Value::Object(obj)) = serde_json::from_str::<serde_json::Value>(&text)
    else {
        return;
    };
    let Some(raw) = obj
        .get("append_system_prompt_file")
        .and_then(serde_json::Value::as_str)
    else {
        return;
    };
    if raw.is_empty() {
        return;
    }
    let raw_path = Path::new(raw);
    let target = if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        config_path
            .parent()
            .unwrap_or(Path::new("."))
            .join(raw_path)
    };
    fp.push_str(&super::shared::file_fp(&target));
}

#[cfg(test)]
#[path = "tests/bundle.rs"]
mod tests;
