//! Store cache and eager-preload helpers for [`super::Shared`]: one shared
//! connection per canonical db path, opened under a dedicated open lock so
//! a preload thread and the first request never run the fresh-DB DDL twice.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, PoisonError};

use super::{Shared, base_key, canonical_db, config_fp, env_hash, evict_one};
use crate::kernel::config::{self, Config};
use crate::kernel::store::{Store, StoreError};

impl Shared {
    /// The one shared Store per canonical db path (answers.md: a
    /// single shared connection, not a pool). Clones share it;
    /// :memory: is never shared — each call opens fresh.
    /// Opens are serialized by `open_lock` (synchronous, no await) and
    /// re-check the cache under it, so concurrent first sessions cannot
    /// open the same db twice.
    pub(crate) fn store(&self, cfg: &Config) -> Result<Store, StoreError> {
        if cfg.db.as_os_str() == ":memory:" {
            return Store::open(":memory:");
        }
        let key = {
            let mut state = self.lock_state();
            if let Some(hit) = state.canonical.get(&cfg.db) {
                hit.clone()
            } else {
                let resolved = canonical_db(&cfg.db);
                state.canonical.insert(cfg.db.clone(), resolved.clone());
                resolved
            }
        };
        if let Some(hit) = self.lock_state().stores.get(&key) {
            return Ok(hit.clone());
        }
        let _guard = self
            .open_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(hit) = self.lock_state().stores.get(&key) {
            return Ok(hit.clone());
        }
        let store = Store::open_with_profile(&key, &cfg.profile)?;
        self.lock_state().stores.insert(key, store.clone());
        Ok(store)
    }

    /// Opens and caches the default-path store (`<config dir>/oir.db`) when
    /// it is not cached yet, so the first request's `store()` hits it.
    pub(crate) fn preload_default_store(&self, env: &BTreeMap<String, String>) {
        let Some(dir) = config::config_dir_from(env) else {
            return;
        };
        // Create the config dir before canonical_db/open: a fresh profile
        // dir would otherwise fall back to the lexical path and fail open.
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        let key = self.canonical_key(&dir.join("oir.db"));
        if self.lock_state().stores.contains_key(&key) {
            return;
        }
        let profile = config::profile_from_env(env, None).unwrap_or_else(|_| "default".to_owned());
        let _guard = self
            .open_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if self.lock_state().stores.contains_key(&key) {
            return;
        }
        if let Ok(store) = Store::open_with_profile(&key, &profile) {
            self.lock_state().stores.insert(key, store);
        }
    }

    /// Loads and caches the base config + prompt bundle for `cwd` under the
    /// same keys the first request uses (no legacy migration: callers check
    /// [`crate::kernel::config::legacy_migration_pending`] first).
    pub(crate) fn preload_config_bundle(&self, cwd: &Path, env: &BTreeMap<String, String>) {
        // Key with the client-visible env: strip spawn-only vars so the
        // first request's config()/bundle() keys hit these entries.
        let keyed = super::super::preload::keying_env(env);
        let env = &keyed;
        let hash = env_hash(env);
        let fp = config_fp(cwd, env);
        let key = base_key(cwd, &fp, hash);
        let cfg: Arc<Config> = if let Some(hit) = self.lock_state().configs.get(&key).cloned() {
            hit
        } else {
            let Ok(cfg) = config::load_base(cwd, env, false) else {
                return;
            };
            let cfg = Arc::new(cfg);
            let mut state = self.lock_state();
            evict_one(&mut state.configs);
            state.configs.insert(key, cfg.clone());
            cfg
        };
        let _ = self.bundle_with(&cfg, env, &fp);
    }

    /// Memoized canonical db path shared by preload and store(): one
    /// lexical path resolves once per daemon, so the preload open seeds
    /// the entry the request's store() hits (macOS /var -> /private/var
    /// readlink chain included). Same contract as the store() cache.
    fn canonical_key(&self, db: &Path) -> PathBuf {
        let mut state = self.lock_state();
        if let Some(hit) = state.canonical.get(db) {
            return hit.clone();
        }
        let resolved = canonical_db(db);
        state.canonical.insert(db.to_path_buf(), resolved.clone());
        resolved
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The preload open and the request's `store()` share one cached
    /// canonical db path: preload seeds `State.canonical`, so the same
    /// lexical path is never canonicalized twice in one daemon.
    #[test]
    fn preload_seeds_canonical_db_memo() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let home = std::env::temp_dir().join(format!("oir_canon_{}_{nanos}", std::process::id()));
        std::fs::create_dir_all(&home).unwrap();
        let env = BTreeMap::from([("HOME".to_string(), home.display().to_string())]);
        let dir = config::config_dir_from(&env).unwrap();
        let db = dir.join("oir.db");
        let shared = Shared::default();
        shared.preload_default_store(&env);
        {
            let st = shared.lock_state();
            assert_eq!(st.stores.len(), 1, "preload caches the default store");
            assert!(st.canonical.contains_key(&db), "preload seeds the memo");
        }
        let first = shared.canonical_key(&db);
        assert_eq!(first, canonical_db(&db), "memo value is canonical");
        assert_eq!(shared.lock_state().canonical.len(), 1, "memo reused");
        let _ = std::fs::remove_dir_all(&home);
    }
}
