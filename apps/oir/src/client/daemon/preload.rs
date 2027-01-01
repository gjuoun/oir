//! Eager startup preload for a daemon spawned by a waiting client:
//! builds the real base config + prompt bundle and opens the default-path
//! store into the shared caches in parallel with the client's connect and
//! request, so the cold one-shot path hits warm caches instead of paying
//! the fresh-store open and prompt build serially. Daemons started by
//! `serve start` (no client waiting) stay lazy and keep the throwaway
//! warmup thread instead.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use super::shared::Shared;

/// Keying env for the shared caches: the daemon process env without the
/// spawn-only OIR_DAEMON_EAGER marker (absent from client request envs).
pub(crate) fn keying_env(env: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut keyed = env.clone();
    keyed.remove("OIR_DAEMON_EAGER");
    keyed
}

/// Spawns the store-open thread first (the long pole) and then the
/// config + bundle thread; both share the process env collected once.
pub(crate) fn spawn(shared: Arc<Shared>, cwd: PathBuf) {
    let env = Arc::clone(shared.process_env());
    spawn_with_env(shared, cwd, &env);
}

/// [`spawn`] with an explicit env: production passes the process env,
/// tests inject one without touching the real environment.
pub(crate) fn spawn_with_env(shared: Arc<Shared>, cwd: PathBuf, env: &BTreeMap<String, String>) {
    let env = Arc::new(keying_env(env));
    // Legacy migration would move files into the config dir; never
    // preload ahead of it (the first request must do it).
    if crate::kernel::config::legacy_migration_pending(&env) {
        return;
    }
    // The fresh store open is the long pole: start it first on its own
    // thread, then build the config + prompt bundle alongside it.
    let store_shared = Arc::clone(&shared);
    let store_env = Arc::clone(&env);
    let _ = std::thread::Builder::new()
        .name("oir-preload-store".to_string())
        .spawn(move || store_shared.preload_default_store(&store_env));
    let _ = std::thread::Builder::new()
        .name("oir-preload".to_string())
        .spawn(move || shared.preload_config_bundle(&cwd, &env));
}
