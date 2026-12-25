//! Per-daemon shared read-only derivations (OIR-73): config, skills,
//! commands, gate base, and the system prompt are built once per
//! fingerprint and shared (as Arc) across sessions instead of being
//! rebuilt per session.
//!
//! Fingerprints are file metadata only (mtime_ns + len) for the config
//! files, SKILL.md files, and command files involved — the same
//! trade-off accepted in answers.md. A changed fingerprint rebuilds the
//! entry; the old Arc stays alive until in-flight sessions drop it.
//! Cache building lives only here; the CLI path never touches this code.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::UNIX_EPOCH;

use crate::kernel::agent;
use crate::kernel::commands::CommandSet;
use crate::kernel::config::{self, CliOverrides, Config, ConfigError};
use crate::kernel::dispatch;
use crate::kernel::gate::GateCtx;
use crate::kernel::llm::ToolDef;
use crate::kernel::mcp;
use crate::kernel::skills::Skills;
use crate::kernel::store::{Store, StoreError};

/// One shared bundle of per-session derivations for a config fingerprint.
pub(crate) struct Bundle {
    pub(crate) skills: Arc<Skills>,
    pub(crate) commands: Arc<CommandSet>,
    pub(crate) system_prompt: Arc<str>,
    pub(crate) tool_defs: Arc<Vec<ToolDef>>,
}

#[derive(Default)]
struct State {
    configs: HashMap<String, Arc<Config>>,
    bundles: HashMap<String, Arc<Bundle>>,
    gates: HashMap<String, GateCtx>,
    supervisors: HashMap<String, Arc<mcp::Supervisor>>,
    stores: HashMap<PathBuf, Store>,
}

/// Per-daemon cache holder. All locking is short and never held across
/// an await (supervisor connect happens outside the lock).
#[derive(Default)]
pub(crate) struct Shared {
    state: Mutex<State>,
}

fn file_fp(path: &Path) -> String {
    match std::fs::metadata(path) {
        Ok(m) => {
            let ns = m
                .modified()
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or(0, |d| d.as_nanos());
            format!("{}:{}:{};", path.display(), m.len(), ns)
        }
        Err(_) => format!("{}:missing;", path.display()),
    }
}

fn config_fp(cwd: &Path, env: &BTreeMap<String, String>) -> String {
    let user = config::config_dir_from(env).map(|d| d.join("config.json"));
    let mut fp = String::new();
    if let Some(p) = &user {
        fp.push_str(&file_fp(p));
    }
    fp.push_str(&file_fp(&cwd.join(".oir").join("config.json")));
    fp
}

fn skill_roots(cfg: &Config, env: &BTreeMap<String, String>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let mut push = |p: PathBuf| {
        if !roots.contains(&p) {
            roots.push(p);
        }
    };
    let home = env.get("HOME").map(PathBuf::from);
    if cfg.skills.shared_roots
        && let Some(h) = &home
    {
        push(h.join(".agents").join("skills"));
    }
    if let Some(dir) = config::config_dir_from(env) {
        push(dir.join("skills"));
    }
    if cfg.skills.shared_roots {
        push(cfg.cwd.join(".agents").join("skills"));
    }
    push(cfg.cwd.join(".oir").join("skills"));
    for sr in &cfg.skills.roots {
        if sr.path.is_empty() {
            continue;
        }
        let p = PathBuf::from(&sr.path);
        let p = if p.is_absolute() {
            p
        } else if let Some(stripped) = sr.path.strip_prefix("~/")
            && let Some(h) = &home
        {
            h.join(stripped)
        } else {
            cfg.cwd.join(p)
        };
        push(p);
    }
    roots
}

fn commands_fp(root: &Path, depth: usize, fp: &mut String) {
    if depth > 4 {
        return;
    }
    let Ok(read) = std::fs::read_dir(root) else {
        fp.push_str(&format!("{}:missing;", root.display()));
        return;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        if entry.file_type().is_ok_and(|t| t.is_dir()) {
            commands_fp(&path, depth + 1, fp);
        } else if path.extension().is_some_and(|x| x == "md") {
            fp.push_str(&file_fp(&path));
        }
    }
}

fn bundle_fp(cfg: &Config, env: &BTreeMap<String, String>) -> String {
    let mut fp = config_fp(&cfg.cwd, env);
    fp.push_str(&format!("{:?}|{:?}|", cfg.skills, env.get("HOME")));
    for root in skill_roots(cfg, env) {
        let Ok(read) = std::fs::read_dir(&root) else {
            fp.push_str(&format!("{}:missing;", root.display()));
            continue;
        };
        let mut dirs: Vec<_> = read
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
            .collect();
        dirs.sort_by_key(std::fs::DirEntry::file_name);
        for d in dirs {
            fp.push_str(&file_fp(&d.path().join("SKILL.md")));
        }
    }
    if let Some(dir) = config::config_dir_from(env) {
        commands_fp(&dir.join("commands"), 0, &mut fp);
    }
    commands_fp(&cfg.cwd.join(".oir").join("commands"), 0, &mut fp);
    fp
}

fn gate_fp(cfg: &Config, env: &BTreeMap<String, String>) -> String {
    format!(
        "{}|{}|{:?}|{:?}",
        cfg.cwd.display(),
        config_fp(&cfg.cwd, env),
        cfg.mode,
        env.get("HOME")
    )
}

fn canonical_db(db: &Path) -> PathBuf {
    if let Ok(p) = std::fs::canonicalize(db) {
        return p;
    }
    match (db.parent(), db.file_name()) {
        (Some(parent), Some(name)) => {
            std::fs::canonicalize(parent).map_or_else(|_| db.to_path_buf(), |dir| dir.join(name))
        }
        _ => db.to_path_buf(),
    }
}

impl Shared {
    fn lock_state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Config for cwd/overrides/env, cached by cwd + overrides + env +
    /// config-file fingerprint. A changed config file misses and the
    /// new value is what the next session sees.
    pub(crate) fn config(
        &self,
        cwd: &Path,
        overrides: &CliOverrides,
        env: &BTreeMap<String, String>,
    ) -> Result<Arc<Config>, ConfigError> {
        let key = format!(
            "{}|{:?}|{:?}|{}",
            cwd.display(),
            overrides,
            env,
            config_fp(cwd, env)
        );
        if let Some(hit) = self.lock_state().configs.get(&key) {
            return Ok(hit.clone());
        }
        let cfg = Arc::new(config::load_with(cwd, overrides, env)?);
        self.lock_state().configs.insert(key, cfg.clone());
        Ok(cfg)
    }

    /// Skills/commands/prompt bundle for cfg; env is the process env.
    pub(crate) fn bundle(&self, cfg: &Config, env: &BTreeMap<String, String>) -> Arc<Bundle> {
        let key = format!("{}|{}", cfg.cwd.display(), bundle_fp(cfg, env));
        if let Some(hit) = self.lock_state().bundles.get(&key) {
            return hit.clone();
        }
        let skills = Arc::new(Skills::load(&cfg.skills, &cfg.cwd, env));
        let commands = Arc::new(CommandSet::load(
            config::config_dir_from(env).as_deref(),
            &cfg.cwd,
        ));
        let home = env.get("HOME").map_or_default(PathBuf::from);
        let section = skills.prompt_section(&cfg.cwd, &home);
        let bundle = Arc::new(Bundle {
            skills,
            commands,
            system_prompt: Arc::from(agent::system_prompt_with_skills(&section)),
            tool_defs: Arc::new(agent::tool_defs()),
        });
        self.lock_state().bundles.insert(key, bundle.clone());
        bundle
    }

    /// GateCtx base (before per-session write_roots), cached by the
    /// config files that carry permissions. Bad rules error here and
    /// are never cached.
    pub(crate) fn gate_base(
        &self,
        cfg: &Config,
        env: &BTreeMap<String, String>,
    ) -> Result<GateCtx, String> {
        let key = gate_fp(cfg, env);
        if let Some(hit) = self.lock_state().gates.get(&key) {
            return Ok(hit.clone());
        }
        let user = config::config_dir_from(env).map(|d| d.join("config.json"));
        let project = cfg.cwd.join(".oir").join("config.json");
        let ctx = dispatch::load_gate_ctx_with(&cfg.cwd, cfg.mode, user.as_deref(), &project)?;
        self.lock_state().gates.insert(key, ctx.clone());
        Ok(ctx)
    }

    /// Shared MCP supervisor per (cwd + servers fingerprint), or None.
    /// Connect runs outside the lock; a raced connect keeps the last Arc.
    pub(crate) async fn supervisor(&self, cfg: &Config) -> Option<Arc<mcp::Supervisor>> {
        if cfg.mcp_servers.is_empty() {
            return None;
        }
        let key = format!("{}|{:?}", cfg.cwd.display(), cfg.mcp_servers);
        if let Some(hit) = self.lock_state().supervisors.get(&key) {
            return Some(hit.clone());
        }
        let sup = Arc::new(mcp::Supervisor::connect(&cfg.mcp_servers, &cfg.cwd).await);
        self.lock_state().supervisors.insert(key, sup.clone());
        Some(sup)
    }

    /// The one shared Store per canonical db path (answers.md: a
    /// single shared connection, not a pool). Clones share it;
    /// :memory: (--no-save) is never shared — each call opens fresh.
    /// The state lock is held across open (synchronous, no await) so
    /// concurrent first sessions cannot open the same db twice.
    pub(crate) fn store(&self, cfg: &Config) -> Result<Store, StoreError> {
        if cfg.no_save || cfg.db.as_os_str() == ":memory:" {
            return Store::open(":memory:");
        }
        let key = canonical_db(&cfg.db);
        let mut state = self.lock_state();
        if let Some(hit) = state.stores.get(&key) {
            return Ok(hit.clone());
        }
        let store = Store::open(&key)?;
        state.stores.insert(key, store.clone());
        Ok(store)
    }

    /// Pre-builds the bundle/gate for cfg so the daemon baseline covers
    /// one-time allocations (moved from server warm_shared).
    pub(crate) fn warm(&self, cfg: &Config, env: &BTreeMap<String, String>) {
        let bundle = self.bundle(cfg, env);
        let _ = bundle.tool_defs.clone();
        let _ = self.gate_base(cfg, env);
    }
}

#[cfg(test)]
#[path = "tests/shared.rs"]
mod tests;
