//! Per-daemon shared read-only derivations (OIR-73): config and
//! the system prompt are built once per
//! fingerprint and shared (as Arc) across sessions instead of being
//! rebuilt per session.
//!
//! Fingerprints are file metadata only (mtime_ns + len) for the config
//! files, the `append_system_prompt_file` target they name, SKILL.md files,
//! and command files involved — the same
//! trade-off accepted in answers.md. A changed fingerprint rebuilds the
//! entry; the old Arc stays alive until in-flight sessions drop it.
//! Cache building lives only here; the CLI path never touches this code.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::UNIX_EPOCH;

use super::bundle::Bundle;
use super::session::Sessions;
use crate::kernel::config::{self, CliOverrides, Config, ConfigError};
use crate::kernel::mcp;
use crate::kernel::store::{Store, StoreError};

const CACHE_CAP: usize = 64;

#[derive(Default)]
struct State {
    configs: HashMap<String, Arc<Config>>,
    bundles: HashMap<String, Arc<Bundle>>,
    supervisors: HashMap<String, Arc<mcp::Supervisor>>,
    stores: HashMap<PathBuf, Store>,
    canonical: HashMap<PathBuf, PathBuf>,
}

/// Drops arbitrary entries until a new insert keeps the map within `CACHE_CAP`.
fn evict_one<K: Eq + std::hash::Hash + Clone, V>(map: &mut HashMap<K, V>) {
    while map.len() >= CACHE_CAP {
        let Some(key) = map.keys().next().cloned() else {
            break;
        };
        map.remove(&key);
    }
}

/// Per-daemon cache holder. All locking is short and never held across
/// an await (supervisor connect happens outside the lock).
#[derive(Default)]
pub(crate) struct Shared {
    state: Mutex<State>,
    /// Per-session running state and pending steer/queue controls.
    pub(crate) sessions: Arc<Sessions>,
    pub(crate) host: super::host_tokens::HostState,
    /// Process environment collected once (not per session/turn).
    env: OnceLock<Arc<BTreeMap<String, String>>>,
    /// Count of file-layer config parses (tests prove warm + first Run share one).
    #[cfg(test)]
    base_loads: std::sync::atomic::AtomicUsize,
}

pub(super) fn file_fp(path: &Path) -> String {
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
    let config_dir = config::config_dir_from(env);
    let user = config_dir.as_ref().map(|d| d.join("config.json"));
    let mut fp = String::new();
    if let Some(p) = &user {
        fp.push_str(&file_fp(p));
        super::bundle::append_file_fp(p, &mut fp);
    }
    let project = cwd.join(".oir").join("config.json");
    fp.push_str(&file_fp(&project));
    super::bundle::append_file_fp(&project, &mut fp);
    // Sub-agent templates are config too: an edited agents/*.md rebuilds.
    if let Some(dir) = &config_dir {
        fp.push_str(&super::bundle::agents_dir_fp(&dir.join("agents")));
    }
    fp.push_str(&super::bundle::agents_dir_fp(
        &cwd.join(".oir").join("agents"),
    ));
    // Peer templates (global + project) are config too: peers/*.md rebuilds.
    if let Some(dir) = &config_dir {
        fp.push_str(&super::bundle::agents_dir_fp(&dir.join("peers")));
    }
    fp.push_str(&super::bundle::agents_dir_fp(
        &cwd.join(".oir").join("peers"),
    ));
    fp
}

fn bundle_fp(cfg: &Config, env: &BTreeMap<String, String>) -> String {
    let mut fp = config_fp(&cfg.cwd, env);
    fp.push_str(&crate::kernel::turn::context_fingerprint(&cfg.cwd, env));
    fp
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

/// Cache key of the file-layer Config: cwd + config-file fingerprint + env
/// hash (hashed, not formatted: Debug of a full process env is several KiB).
fn base_key(cwd: &Path, env: &BTreeMap<String, String>) -> String {
    use std::hash::{Hash, Hasher};
    let mut key = format!("{}|{}", cwd.display(), config_fp(cwd, env));
    key.push('|');
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for (k, v) in env {
        k.hash(&mut hasher);
        v.hash(&mut hasher);
    }
    key.push_str(&format!("{:016x}", hasher.finish()));
    key
}

/// Cache key of an override-applied Config: the base key plus every override
/// field, length-prefixed so no two override sets can collide.
fn applied_key(base: &str, o: &CliOverrides) -> String {
    use std::fmt::Write as _;
    let mut key = String::from(base);
    key.push_str("|o:");
    for part in [&o.model, &o.session, &o.effort, &o.output_format] {
        match part {
            Some(v) => {
                let _ = write!(key, "{}:{v}", v.len());
            }
            None => key.push('-'),
        }
        key.push(';');
    }
    key.push(if o.continue_last { 'c' } else { '-' });
    key.push(if o.fast { 'f' } else { '-' });
    key.push(if o.interactive { 'i' } else { '-' });
    key
}

impl Shared {
    /// The daemon's process environment, collected once and shared.
    pub(crate) fn process_env(&self) -> &Arc<BTreeMap<String, String>> {
        self.env
            .get_or_init(|| Arc::new(std::env::vars().collect()))
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
    /// Config for cwd/overrides/env. The file-layer Config is cached by
    /// cwd + config-file fingerprint + env hash; per-request CLI overrides
    /// are applied on a clone of that base, so warm (default overrides) and
    /// the first Run share one parsed Config. A changed config file misses
    /// and the new value is what the next session sees.
    pub(crate) fn config(
        &self,
        cwd: &Path,
        overrides: &CliOverrides,
        env: &BTreeMap<String, String>,
    ) -> Result<Arc<Config>, ConfigError> {
        let base_key = base_key(cwd, env);
        let base = self.base_config(&base_key, cwd, env)?;
        if overrides == &CliOverrides::default() {
            return Ok(base);
        }
        // Cache the override-applied Config too: every CLI Run carries the
        // same effort/output_format overrides, so concurrent sessions in one
        // cwd share one Arc instead of cloning the whole Config each (C-4).
        let applied_key = applied_key(&base_key, overrides);
        if let Some(hit) = self.lock_state().configs.get(&applied_key) {
            return Ok(hit.clone());
        }
        let applied = Arc::new(config::apply_overrides(&base, overrides));
        let mut state = self.lock_state();
        evict_one(&mut state.configs);
        state.configs.insert(applied_key, applied.clone());
        Ok(applied)
    }

    fn base_config(
        &self,
        key: &str,
        cwd: &Path,
        env: &BTreeMap<String, String>,
    ) -> Result<Arc<Config>, ConfigError> {
        if let Some(hit) = self.lock_state().configs.get(key) {
            return Ok(hit.clone());
        }
        #[cfg(test)]
        self.base_loads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cfg = Arc::new(config::load_base(cwd, env)?);
        let mut state = self.lock_state();
        evict_one(&mut state.configs);
        state.configs.insert(key.to_string(), cfg.clone());
        Ok(cfg)
    }

    #[cfg(test)]
    pub(crate) fn base_loads(&self) -> usize {
        self.base_loads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Prompt bundle for cfg; env is the process env.
    pub(crate) fn bundle(&self, cfg: &Config, env: &BTreeMap<String, String>) -> Arc<Bundle> {
        // Cleared peer templates and experimental_layerfs shape their own bundle.
        let key = format!(
            "{}|{}|{}|{}",
            cfg.cwd.display(),
            bundle_fp(cfg, env),
            cfg.peer_templates.len(),
            cfg.experimental_layerfs
        );
        if let Some(hit) = self.lock_state().bundles.get(&key) {
            return hit.clone();
        }
        let bundle = Bundle::build(cfg, env);
        let mut state = self.lock_state();
        evict_one(&mut state.bundles);
        state.bundles.insert(key, bundle.clone());
        bundle
    }

    /// Shared MCP supervisor per (cwd + servers fingerprint), or None.
    /// Connect runs outside the lock; servers connect in parallel with each
    /// handshake bounded by CONNECT_TIMEOUT; a raced connect keeps the last Arc.
    pub(crate) async fn supervisor(&self, cfg: &Config) -> Option<Arc<mcp::Supervisor>> {
        if cfg.mcp_servers.is_empty() {
            return None;
        }
        let key = format!("{}|{:?}", cfg.cwd.display(), cfg.mcp_servers);
        if let Some(hit) = self.lock_state().supervisors.get(&key) {
            return Some(hit.clone());
        }
        let sup = Arc::new(mcp::Supervisor::connect(&cfg.mcp_servers, &cfg.cwd).await);
        let mut state = self.lock_state();
        evict_one(&mut state.supervisors);
        state.supervisors.insert(key, sup.clone());
        Some(sup)
    }

    /// The one shared Store per canonical db path (answers.md: a
    /// single shared connection, not a pool). Clones share it;
    /// :memory: is never shared — each call opens fresh.
    /// The state lock is held across open (synchronous, no await) so
    /// concurrent first sessions cannot open the same db twice.
    pub(crate) fn store(&self, cfg: &Config) -> Result<Store, StoreError> {
        if cfg.db.as_os_str() == ":memory:" {
            return Store::open(":memory:");
        }
        let mut state = self.lock_state();
        let key = if let Some(hit) = state.canonical.get(&cfg.db) {
            hit.clone()
        } else {
            let resolved = canonical_db(&cfg.db);
            state.canonical.insert(cfg.db.clone(), resolved.clone());
            resolved
        };
        if let Some(hit) = state.stores.get(&key) {
            return Ok(hit.clone());
        }
        let store = Store::open(&key)?;
        state.stores.insert(key, store.clone());
        Ok(store)
    }

    /// Flushes every shared Store before the daemon exits on shutdown so
    /// any buffered pending events become durable.
    pub(crate) fn flush_stores(&self) {
        let stores: Vec<Store> = {
            let state = self.lock_state();
            state.stores.values().cloned().collect()
        };
        for mut store in stores {
            let _ = store.flush();
        }
    }
}

#[cfg(test)]
#[path = "tests/shared.rs"]
mod tests;
