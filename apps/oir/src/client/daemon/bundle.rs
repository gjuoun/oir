//! Per-daemon shared per-config bundle (OIR-73 / OIR-74): system
//! prompt and hook specs built once
//! per config fingerprint and shared as Arc across sessions.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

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
    /// Build a bundle for cfg; `hooks` is cloned once per bundle. Tool
    /// defs are built lazily by the first turn's step, not here.
    pub(crate) fn build(
        cfg: &Config,
        _env: &BTreeMap<String, String>,
        project_context: Option<Arc<str>>,
    ) -> Arc<Bundle> {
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
                &cfg.subagent_templates,
                &cfg.peer_templates,
                &cfg.peer_errors,
                cfg.peer_max_parallel,
                project_context,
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

/// Background first-touch rehearsal: throwaway migration-free load/bundle.
pub(crate) fn warmup_all() {
    crate::kernel::store::warmup();
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    if let Ok(cfg) = crate::kernel::config::load_base(&cwd, &env, false) {
        let agent_dir = crate::kernel::config::config_dir_from(&env);
        let (files, _) = turn::load_with_fingerprint(&cfg.cwd, agent_dir.as_deref());
        let project_context = turn::render_project_context(&files).map(Arc::from);
        let _bundle = Bundle::build(&cfg, &env, project_context);
    }
}

/// Adds the metadata fingerprint of the `append_system_prompt_file` target
/// a config.json names (resolved like the loader: relative to the config
/// file's directory) so an edited append file rebuilds the cached
/// Config/Bundle exactly like an edited config.json. No such key: no-op.
/// Memo of each config path's last-seen metadata fingerprint and the
/// parsed `append_system_prompt_file` target (None when the value is absent).
type TargetMemo = Mutex<HashMap<PathBuf, (String, Option<PathBuf>)>>;

fn append_targets() -> &'static TargetMemo {
    static MEMO: OnceLock<TargetMemo> = OnceLock::new();
    MEMO.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(super) fn append_file_fp(config_path: &Path, meta: &str, fp: &mut String) {
    let cached = {
        let map = append_targets()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        map.get(config_path)
            .and_then(|(seen, target)| (seen == meta).then(|| target.clone()))
    };
    let target = if let Some(hit) = cached {
        hit
    } else {
        let parsed = parse_append_target(config_path);
        append_targets()
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(config_path.to_path_buf(), (meta.to_owned(), parsed.clone()));
        parsed
    };
    if let Some(target) = target {
        fp.push_str(&crate::kernel::turn::meta_fp(&target));
    }
}

fn parse_append_target(config_path: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(config_path).ok()?;
    if !text.contains("append_system_prompt_file") {
        return None;
    }
    let serde_json::Value::Object(obj) = serde_json::from_str::<serde_json::Value>(&text).ok()?
    else {
        return None;
    };
    let raw = obj.get("append_system_prompt_file")?.as_str()?;
    if raw.is_empty() {
        return None;
    }
    let raw_path = Path::new(raw);
    Some(if raw_path.is_absolute() {
        raw_path.to_path_buf()
    } else {
        config_path
            .parent()
            .unwrap_or(Path::new("."))
            .join(raw_path)
    })
}

/// Metadata fingerprint of one templates directory (agents/ or peers/):
/// every `*.md` entry's name, length and mtime, sorted (extension case
/// matches the loader, symlinks are followed). Missing dir hashes as empty.
pub(super) fn agents_dir_fp(dir: &Path) -> String {
    use std::time::UNIX_EPOCH;
    let mut entries: Vec<(String, u64, u128)> = Vec::new();
    if let Ok(read) = std::fs::read_dir(dir) {
        for entry in read.flatten() {
            let path = entry.path();
            let __i1 = !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md"));
            if __i1 {
                continue;
            }
            // A dangling symlink is still a template entry (it shadows
            // a global template and loads as an error), so fall back to
            // the link metadata to keep it in the fingerprint.
            let meta = std::fs::metadata(&path).or_else(|_| std::fs::symlink_metadata(&path));
            if let Ok(m) = meta {
                let __c1 = m.modified();
                let __c2 = __c1.ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
                let ns = __c2.map_or(0, |d| d.as_nanos());
                entries.push((
                    path.file_name().map_or_else(
                        || entry.file_name().to_string_lossy().into_owned(),
                        |n| n.to_string_lossy().into_owned(),
                    ),
                    m.len(),
                    ns,
                ));
            }
        }
    }
    entries.sort();
    let mut out = format!("{}:{};", dir.display(), entries.len());
    for (name, len, ns) in entries {
        out.push_str(&format!("{name}:{len}:{ns};"));
    }
    out
}

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/bundle.rs"]
mod tests;
