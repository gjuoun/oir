//! Per-daemon shared read-only derivations (OIR-73): config and the system
//! prompt build once per fingerprint and stay shared as Arc across sessions.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::bundle::Bundle;
use super::fp::{config_fp, env_hash};
use super::session::Sessions;
use crate::kernel::config::{self, CliOverrides, Config, ConfigError};
use crate::kernel::mcp;
use crate::kernel::store::Store;

const CACHE_CAP: usize = 64;

#[derive(Default)]
struct State {
    configs: HashMap<String, Arc<Config>>,
    bundles: HashMap<String, Arc<Bundle>>,
    supervisors: HashMap<String, Arc<mcp::Supervisor>>,
    stores: HashMap<PathBuf, Store>,
    canonical: HashMap<PathBuf, PathBuf>,
    /// Last file-layer fingerprint computed by `config()`, keyed by the
    /// exact Config Arc it was computed for (ptr_eq) so a different
    /// cfg/profile can never reuse it; `bundle()` uses it on a hit.
    fp_memo: Option<(Arc<Config>, String)>,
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

/// Per-daemon cache holder. Locking is short, never held across an await.
#[derive(Default)]
pub(crate) struct Shared {
    state: Mutex<State>,
    /// Serializes store opens (fresh-DB DDL) across threads; never held
    /// with `state` held, so cache reads never wait on an open.
    open_lock: Mutex<()>,
    /// Per-session running state and pending steer/queue controls.
    pub(crate) sessions: Arc<Sessions>,
    /// Process environment collected once (not per session/turn).
    env: OnceLock<Arc<BTreeMap<String, String>>>,
    /// Count of file-layer config parses (tests prove warm + first Run share one).
    #[cfg(test)]
    base_loads: std::sync::atomic::AtomicUsize,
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

/// Cache key of the file-layer Config: cwd + config fingerprint + env hash.
fn base_key(cwd: &Path, fp: &str, hash: u64) -> String {
    format!("{}|{fp}|{hash:016x}", cwd.display())
}

/// Env copy whose OIR_PROFILE resolves to `profile` (cfg.profile).
fn env_with_profile(env: &BTreeMap<String, String>, profile: &str) -> BTreeMap<String, String> {
    let mut adjusted = env.clone();
    adjusted.insert("OIR_PROFILE".to_string(), profile.to_string());
    adjusted
}

/// Bundle cache key: length-prefixed fingerprints so concatenating a
/// cfg_fp and context_fp pair can never collide with another pair.
fn bundle_key(cfg: &Config, cfg_fp: &str, context_fp: &str) -> String {
    format!(
        "{}|{}:{cfg_fp}{}:{context_fp}|{}|{}",
        cfg.cwd.display(),
        cfg_fp.len(),
        context_fp.len(),
        cfg.peer_templates.len(),
        cfg.peer_errors.len()
    )
}

/// Cache key of an override-applied Config: base key + every override field.
fn applied_key(base: &str, o: &CliOverrides) -> String {
    use std::fmt::Write as _;
    let mut key = String::from(base);
    key.push_str("|o:");
    for part in [
        &o.profile,
        &o.model,
        &o.session,
        &o.effort,
        &o.output_format,
    ] {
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
    /// Config for cwd/overrides/env: file-layer Config cached by cwd +
    /// config fingerprint + env hash; CLI overrides apply on a clone of
    /// that base. A changed config file misses and the next session sees it.
    pub(crate) fn config(
        &self,
        cwd: &Path,
        overrides: &CliOverrides,
        env: &BTreeMap<String, String>,
    ) -> Result<Arc<Config>, ConfigError> {
        // A `--profile` override selects a different config root
        // (OIR-191): fold it into the env map for the file-layer load,
        // skipping the clone only when OIR_PROFILE already equals the
        // normalized override (baseline load_with semantics otherwise).
        let effective;
        let env = match overrides.profile.as_deref() {
            Some(raw)
                if env.get("OIR_PROFILE").is_some_and(|v| {
                    config::normalize_profile(raw).ok().as_deref() == Some(v.as_str())
                }) =>
            {
                env
            }
            Some(raw) => {
                effective = config::effective_env(env, Some(raw))?;
                &effective
            }
            None => env,
        };
        let hash = env_hash(env);
        let fp = config_fp(cwd, env);
        let base_key = base_key(cwd, &fp, hash);
        let base = self.base_config(&base_key, cwd, env)?;
        let cfg = if overrides == &CliOverrides::default() {
            base
        } else {
            // Cache the override-applied Config too (C-4), shared across sessions.
            let applied_key = applied_key(&base_key, overrides);
            if let Some(hit) = self.lock_state().configs.get(&applied_key) {
                hit.clone()
            } else {
                let applied = Arc::new(config::apply_overrides(&base, overrides));
                let mut state = self.lock_state();
                evict_one(&mut state.configs);
                state.configs.insert(applied_key, applied.clone());
                applied
            }
        };
        self.lock_state().fp_memo = Some((cfg.clone(), fp));
        Ok(cfg)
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
        let cfg = Arc::new(config::load_base(cwd, env, true)?);
        let mut state = self.lock_state();
        evict_one(&mut state.configs);
        state.configs.insert(key.to_string(), cfg.clone());
        Ok(cfg)
    }

    #[cfg(test)]
    pub(crate) fn base_loads(&self) -> usize {
        self.base_loads.load(std::sync::atomic::Ordering::Relaxed)
    }

    /// Prompt bundle for cfg; env is the process env, adjusted so
    /// OIR_PROFILE resolves to cfg.profile before any keying.
    pub(crate) fn bundle(&self, cfg: &Config, env: &BTreeMap<String, String>) -> Arc<Bundle> {
        let effective;
        let env = match config::profile_from_env(env, None).ok().as_deref() {
            Some(profile) if profile == cfg.profile.as_str() => env,
            _ => {
                effective = env_with_profile(env, &cfg.profile);
                &effective
            }
        };
        let cached = {
            let state = self.lock_state();
            state
                .fp_memo
                .as_ref()
                .and_then(|(memo, fp)| std::ptr::eq(Arc::as_ptr(memo), cfg).then(|| fp.clone()))
        };
        let fp = cached.unwrap_or_else(|| config_fp(&cfg.cwd, env));
        self.bundle_with(cfg, env, &fp)
    }

    /// Bundle keyed by file-layer fingerprint cfg_fp + project-context
    /// fingerprint + peer template shape; built on miss and cached.
    fn bundle_with(
        &self,
        cfg: &Config,
        env: &BTreeMap<String, String>,
        cfg_fp: &str,
    ) -> Arc<Bundle> {
        // One project-context walk yields both the fingerprint and the files.
        let agent_dir = config::config_dir_from(env);
        let (files, context_fp) =
            crate::kernel::turn::load_with_fingerprint(&cfg.cwd, agent_dir.as_deref());
        let key = bundle_key(cfg, cfg_fp, &context_fp);
        if let Some(hit) = self.lock_state().bundles.get(&key) {
            return hit.clone();
        }
        let project_context = crate::kernel::turn::render_project_context(&files).map(Arc::from);
        let bundle = Bundle::build(cfg, env, project_context);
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

#[path = "shared_stores.rs"]
mod stores;

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/shared.rs"]
mod tests;

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/shared_preload.rs"]
mod preload_tests;
