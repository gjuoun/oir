//! Per-daemon shared per-config bundle (OIR-73 / OIR-74): system
//! prompt and hook specs built once
//! per config fingerprint and shared as Arc across sessions.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use crate::kernel::agent;
use crate::kernel::config::Config;
use crate::kernel::hooks::HookSpec;
use crate::kernel::turn;

/// One shared bundle of per-session derivations for a config fingerprint.
pub(crate) struct Bundle {
    /// Base system prompt (preamble); what children inherit.
    pub(crate) system_prompt: Arc<str>,
    /// Config `append_system_prompt`, root turns only.
    pub(crate) append_system_prompt: Option<Arc<str>>,
    pub(crate) hooks: Arc<Vec<HookSpec>>,
    /// Fully assembled root system prompt (base + rules + codemode +
    /// append + project context + cwd), shared across sessions. None when
    /// the config has MCP servers (their catalog is attached per session).
    pub(crate) root_system: Option<Arc<str>>,
}

impl Bundle {
    /// Build a bundle for cfg; `hooks` is cloned once per bundle and
    /// the process-wide worker tool defs are prewarmed here.
    pub(crate) fn build(cfg: &Config, _env: &BTreeMap<String, String>) -> Arc<Bundle> {
        let _ = turn::worker_tool_defs();
        let system_prompt: Arc<str> = Arc::from(agent::system_prompt());
        let append_system_prompt: Option<Arc<str>> =
            cfg.append_system_prompt.as_deref().map(Arc::from);
        let root_system = cfg.mcp_servers.is_empty().then(|| {
            turn::root_system_prompt(
                crate::kernel::subagent::Limits::from_config(cfg),
                cfg.subagents,
                Some(&system_prompt),
                append_system_prompt.as_ref(),
                &cfg.cwd,
            )
        });
        Arc::new(Bundle {
            system_prompt,
            append_system_prompt,
            hooks: Arc::new(cfg.hooks.clone()),
            root_system,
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
