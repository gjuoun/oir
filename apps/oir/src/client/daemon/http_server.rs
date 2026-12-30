//! HTTP server lifecycle: axum on its own multi-thread runtime in a
//! dedicated OS thread, bound to `127.0.0.1:0` (OS-assigned port).
//!
//! The daemon itself stays on its current-thread `LocalSet` runtime
//! (spawn_local tasks, `Rc<Notify>`); axum/hyper futures need `Send`,
//! so the HTTP plane runs beside it instead of forcing a daemon-wide
//! runtime migration. The two planes share state read-wise: HTTP
//! handlers resolve the shared `Store` through `Shared` (daemon config
//! dir's default config) and subscribe to that store's hub.
//!
//! The bound port and bearer token are readable from
//! [`HttpHandle::addr`] / [`HttpHandle::port`] / [`HttpHandle::token`]
//! (for tests and for writing `daemon.json`); when a daemon.json path
//! is given they are also written there as
//! `{"addr": "127.0.0.1:<port>", "port": <port>, "token": "…", "pid": N}`
//! and removed on graceful stop. Token: env `OIR_API_TOKEN` when set
//! (non-empty), else 32 random bytes hex-encoded at startup.

use std::collections::BTreeMap;
use std::io;
use std::net::{SocketAddr, TcpListener as StdTcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use tokio::sync::watch;

use super::http::{HttpState, StoreSource, router};
use super::shared::Shared;
use crate::kernel::config::CliOverrides;

const GRACEFUL_TIMEOUT: Duration = Duration::from_secs(2);
static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Handle to the running HTTP plane. `stop` signals graceful shutdown
/// (bounded, so idle SSE streams cannot hang daemon exit) and joins
/// the server thread; the daemon.json file is removed if present.
pub struct HttpHandle {
    addr: SocketAddr,
    token: String,
    shutdown: watch::Sender<bool>,
    join: Option<std::thread::JoinHandle<()>>,
    daemon_json: Option<PathBuf>,
}

impl HttpHandle {
    /// Bound loopback address (always `127.0.0.1`).
    pub fn addr(&self) -> SocketAddr {
        self.addr
    }

    /// OS-assigned bound port.
    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    /// Bearer token clients must present (`Authorization: Bearer …`).
    pub fn token(&self) -> &str {
        &self.token
    }

    /// Graceful stop: signal, join the server thread, remove daemon.json.
    pub fn stop(mut self) {
        self.shutdown_inner();
    }

    fn shutdown_inner(&mut self) {
        let _ = self.shutdown.send(true);
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
        if let Some(path) = &self.daemon_json {
            let _ = std::fs::remove_file(path);
        }
    }
}

impl Drop for HttpHandle {
    fn drop(&mut self) {
        // Signal only: explicit `stop` joins; a dropped handle must not
        // block (the timeout inside the thread bounds its exit anyway).
        let _ = self.shutdown.send(true);
    }
}

/// Resolves the bearer token: `OIR_API_TOKEN` when set and non-empty,
/// else a fresh random token.
pub fn resolve_token(env: &BTreeMap<String, String>) -> String {
    if let Some(t) = env.get("OIR_API_TOKEN").filter(|t| !t.is_empty()) {
        return t.clone();
    }
    random_token()
}

fn random_token() -> String {
    #[cfg(unix)]
    {
        use std::io::Read as _;
        let mut buf = [0u8; 32];
        if let Ok(mut f) = std::fs::File::open("/dev/urandom")
            && f.read_exact(&mut buf).is_ok()
        {
            return hex(&buf);
        }
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed);
    let mut hasher = Sha256::new();
    hasher.update(format!("{}:{}:{n}", std::process::id(), nanos).as_bytes());
    hex(&hasher.finalize())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(out, "{b:02x}");
    }
    out
}

/// Daemon wiring: state whose store source resolves `shared.store(cfg)`
/// over the daemon config dir's default config (daemon cwd + process
/// env, default overrides), cached by `Shared`. Returns the state and
/// its bearer token (same value `HttpHandle::token` exposes).
pub(crate) fn daemon_state(
    shared: &Arc<Shared>,
    cwd: PathBuf,
    env: Arc<BTreeMap<String, String>>,
) -> (HttpState, String) {
    let token = resolve_token(&env);
    let source_shared = shared.clone();
    let source: StoreSource = Arc::new(move || {
        let cfg = source_shared
            .config(&cwd, &CliOverrides::default(), &env)
            .map_err(|e| e.to_string())?;
        source_shared.store(&cfg).map_err(|e| e.to_string())
    });
    (HttpState::new(token.clone(), source), token)
}

/// Binds `127.0.0.1:0` synchronously, spawns the axum thread, and
/// (optionally) writes daemon.json. Returns readable addr/port/token.
pub(crate) fn spawn_http(state: HttpState, daemon_json: Option<PathBuf>) -> io::Result<HttpHandle> {
    let listener = StdTcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    listener.set_nonblocking(true)?;
    let token = state.token().to_owned();
    let (shutdown_tx, mut shutdown_rx) = watch::channel(false);
    let join = std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
        else {
            return;
        };
        rt.block_on(async move {
            use std::future::IntoFuture as _;

            let Ok(listener) = TcpListener::from_std(listener) else {
                return;
            };
            // Two-phase: `serve` runs until the shutdown signal, and
            // only the post-signal drain is bounded by GRACEFUL_TIMEOUT
            // (idle SSE streams must not hang daemon exit). Wrapping the
            // whole serve in that timeout would kill the HTTP plane
            // GRACEFUL_TIMEOUT after startup.
            let mut graceful_rx = shutdown_rx.clone();
            let graceful = async move {
                let _ = graceful_rx.changed().await;
            };
            let mut serve = Box::pin(
                axum::serve(listener, router(state))
                    .with_graceful_shutdown(graceful)
                    .into_future(),
            );
            tokio::select! {
                _ = &mut serve => {}
                _ = shutdown_rx.changed() => {
                    let _ = tokio::time::timeout(GRACEFUL_TIMEOUT, &mut serve).await;
                }
            }
        });
    });
    if let Some(path) = &daemon_json {
        write_daemon_json(path, addr, &token);
    }
    Ok(HttpHandle {
        addr,
        token,
        shutdown: shutdown_tx,
        join: Some(join),
        daemon_json,
    })
}

/// Starts the daemon HTTP plane and writes daemon.json at `json_path`.
pub(crate) fn spawn_for_daemon(
    shared: &Arc<Shared>,
    cwd: PathBuf,
    env: Arc<BTreeMap<String, String>>,
    json_path: Option<PathBuf>,
) -> io::Result<HttpHandle> {
    let (state, _token) = daemon_state(shared, cwd, env);
    spawn_http(state, json_path)
}

fn write_daemon_json(path: &Path, addr: SocketAddr, token: &str) {
    use std::io::Write as _;
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let body = serde_json::json!({
        "addr": addr.to_string(),
        "port": addr.port(),
        "token": token,
        "pid": std::process::id(),
    });
    // Atomic 0600 write (temp file + rename), matching the global
    // registry at ~/.oir/daemon.json (OIR-191).
    let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    #[allow(unused_mut)]
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    if let Ok(mut file) = options.open(&tmp)
        && file.write_all(body.to_string().as_bytes()).is_ok()
    {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
        }
        let _ = std::fs::rename(&tmp, path);
    }
}
