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
    let user = config::config_dir_from(env).map(|d| d.join("config.json"));
    let mut fp = String::new();
    if let Some(p) = &user {
        fp.push_str(&file_fp(p));
        super::bundle::append_file_fp(p, &mut fp);
    }
    let project = cwd.join(".oir").join("config.json");
    fp.push_str(&file_fp(&project));
    super::bundle::append_file_fp(&project, &mut fp);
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
        let base = self.base_config(cwd, env)?;
        if overrides == &CliOverrides::default() {
            return Ok(base);
        }
        Ok(Arc::new(config::apply_overrides(&base, overrides)))
    }

    fn base_config(
        &self,
        cwd: &Path,
        env: &BTreeMap<String, String>,
    ) -> Result<Arc<Config>, ConfigError> {
        // Hash env instead of formatting the whole map (Debug of a full
        // process env is several KiB per request).
        let mut key = format!("{}|{}", cwd.display(), config_fp(cwd, env));
        key.push('|');
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::collections::hash_map::DefaultHasher::new();
            for (k, v) in env {
                k.hash(&mut hasher);
                v.hash(&mut hasher);
            }
            hasher.finish()
        };
        key.push_str(&format!("{hash:016x}"));
        if let Some(hit) = self.lock_state().configs.get(&key) {
            return Ok(hit.clone());
        }
        #[cfg(test)]
        self.base_loads
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let cfg = Arc::new(config::load_base(cwd, env)?);
        let mut state = self.lock_state();
        evict_one(&mut state.configs);
        state.configs.insert(key, cfg.clone());
        Ok(cfg)
    }

    #[cfg(test)]
    pub(crate) fn base_loads(&self) -> usize {
        self.base_loads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Prompt bundle for cfg; env is the process env.
    pub(crate) fn bundle(&self, cfg: &Config, env: &BTreeMap<String, String>) -> Arc<Bundle> {
        let key = format!("{}|{}", cfg.cwd.display(), bundle_fp(cfg, env));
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
