//! Daemon server: Unix-socket JSON-lines server that stays resident until
//! a client sends the shutdown request.

use std::fs::{File, OpenOptions, TryLockError};
use std::io::ErrorKind;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Notify;

use super::connection::handle_connection;
use super::http_server::{HttpHandle, spawn_for_daemon};
use super::paths::DaemonPaths;
use super::proto::VERSION;
use super::registry::{DaemonRegistry, now_secs, remove_registry_if_pid, write_registry};
use super::shared::Shared;
use super::spawn::{self, wait_http_deferral};
use super::transport::{self, DaemonListener};

const MAX_LOG_BYTES: u64 = 1 << 20;
const LOCK_TIMEOUT: Duration = Duration::from_secs(5);
const LOCK_POLL: Duration = Duration::from_millis(5);

/// Result of binding the daemon socket. `Bound` carries the startup lock
/// guard, which must be held until the daemon is ready to accept.
pub(crate) enum BindOutcome {
    Bound {
        listener: DaemonListener,
        lock: File,
    },
    AlreadyRunning,
}

/// Takes the per-config-dir startup lock, polling until it is free.
async fn acquire_startup_lock(path: &Path) -> std::io::Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(path)?;
    let start = tokio::time::Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {
                if start.elapsed() >= LOCK_TIMEOUT {
                    return Err(std::io::Error::new(
                        ErrorKind::TimedOut,
                        "daemon startup lock timed out",
                    ));
                }
                tokio::time::sleep(LOCK_POLL).await;
            }
            Err(TryLockError::Error(err)) => return Err(err),
        }
    }
}

/// Binds the socket under the startup lock, detecting an already-live daemon
/// or replacing a stale socket file left by a crashed daemon. The lock
/// serializes concurrent starters, so no daemon is ever mid-bind (between
/// bind and listen) while another decides the socket is stale.
pub(crate) async fn bind_with_stale(paths: &DaemonPaths) -> std::io::Result<BindOutcome> {
    std::fs::create_dir_all(&paths.dir)?;
    transport::create_socket_parent(&paths.socket)?;
    let lock = acquire_startup_lock(&paths.lock).await?;
    if transport::connect(&paths.socket).await.is_ok() {
        return Ok(BindOutcome::AlreadyRunning);
    }
    // Unix: a bind AddrInUse here means a stale socket file from a crashed
    // daemon (the lock rules out a mid-bind daemon, and a live one would
    // have accepted the probe above), so unlink and retry once. Windows
    // named pipes have no stale file: a dead daemon's name is free.
    #[cfg(unix)]
    match DaemonListener::bind(&paths.socket) {
        Ok(listener) => Ok(BindOutcome::Bound { listener, lock }),
        Err(err) if err.kind() == ErrorKind::AddrInUse => {
            transport::remove_socket_file(&paths.socket);
            let listener = DaemonListener::bind(&paths.socket)?;
            Ok(BindOutcome::Bound { listener, lock })
        }
        Err(err) => Err(err),
    }
    #[cfg(not(unix))]
    {
        let listener = DaemonListener::bind(&paths.socket)?;
        Ok(BindOutcome::Bound { listener, lock })
    }
}

/// Appends one line to the daemon log file (never stderr).
pub(crate) fn append_log(path: &Path, message: &str) {
    use std::io::Write as _;
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{message}");
    }
}

fn truncate_large_log(path: &Path) {
    if let Ok(meta) = std::fs::metadata(path)
        && meta.len() > MAX_LOG_BYTES
    {
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .truncate(true)
            .open(path);
    }
}

/// Daemon entry point (invoked as oir __daemon).
pub fn serve() -> ExitCode {
    let shared = Arc::new(Shared::default());
    // A daemon spawned by a waiting client preloads the real config,
    // bundle and default store into the shared caches while that client
    // connects; an idle `serve start` daemon stays lazy (SU-3) and keeps
    // the throwaway first-touch rehearsal instead.
    if spawn::daemon_eager() {
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        super::preload::spawn(Arc::clone(&shared), cwd);
    } else {
        let _ = std::thread::Builder::new()
            .name("oir-sqlite-warm".to_string())
            .stack_size(1024 * 1024)
            .spawn(super::bundle::warmup_all);
    }
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return ExitCode::from(1);
    };
    let local = tokio::task::LocalSet::new();
    rt.block_on(local.run_until(run_daemon(shared)))
}

async fn run_daemon(shared: Arc<Shared>) -> ExitCode {
    let env = shared.process_env().clone();
    let paths = DaemonPaths::from_env(&env);
    let (mut listener, startup_lock) = match bind_with_stale(&paths).await {
        Ok(BindOutcome::Bound { listener, lock }) => (listener, lock),
        Ok(BindOutcome::AlreadyRunning) => return ExitCode::SUCCESS,
        Err(e) => {
            append_log(&paths.log, &format!("bind failed: {e}"));
            return ExitCode::from(1);
        }
    };

    // Startup log lines are written before accept (a crash -9 right after
    // a one-shot turn must still leave them); the HTTP plane's own lines
    // ride the deferred background thread below.
    // No TLS/codemode warm-up at startup (SZ-3): both build lazily on
    // first use, so an idle daemon neither retains the root store or
    // pristine QuickJS sandboxes nor fragments the malloc zone with
    // transient warm-up allocations.
    // No config/bundle retention at startup (SU-3): config, prompt
    // bundle and AGENTS.md project context build lazily on the first
    // request (the warmup thread rehearses them throwaway-style), so an
    // idle daemon never retains a large AGENTS.md in RSS.
    if let Err(e) = std::fs::write(&paths.pid, format!("{}\n", std::process::id())) {
        append_log(&paths.log, &format!("pid write failed: {e}"));
        transport::remove_socket_file(&paths.socket);
        return ExitCode::from(1);
    }
    truncate_large_log(&paths.log);
    append_log(
        &paths.log,
        &format!(
            "daemon starting pid={} version={VERSION}\ndaemon ready",
            std::process::id()
        ),
    );
    // Loopback HTTP plane on its own runtime thread (this daemon
    // stays current-thread + LocalSet). Failure to
    // bind HTTP must not take the socket daemon down with it. It
    // spawns on a background thread together with the global
    // discovery registry (~/.oir/daemon.json) write, so the accept
    // loop below starts immediately and first-request handling (the
    // cold one-shot path) overlaps them instead of waiting serially.
    // A registry failure is logged, not fatal: the socket daemon
    // still serves clients. The handle arrives over the channel and
    // is stopped at shutdown.
    let (http_tx, http_rx) = std::sync::mpsc::channel::<Option<HttpHandle>>();
    let (cancel_tx, cancel_rx) = std::sync::mpsc::channel::<()>();
    {
        let shared_bg = Arc::clone(&shared);
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        let env = shared.process_env().clone();
        let daemon_json = paths.dir.join("daemon.json");
        let registry = paths.registry.clone();
        let socket = paths.socket.display().to_string();
        let log = paths.log.clone();
        let eager = spawn::daemon_eager();
        let spawned = std::thread::Builder::new()
            .name("oir-daemon-http".to_string())
            .spawn(move || {
                // Eager daemons defer the HTTP plane off the cold
                // first-request window; an early shutdown skips it.
                // Lazy daemons start it immediately (no grace eaten).
                if wait_http_deferral(&cancel_rx, eager) {
                    let _ = http_tx.send(None);
                    return;
                }
                let handle = match spawn_for_daemon(&shared_bg, cwd, env, Some(daemon_json)) {
                    Ok(h) => {
                        append_log(
                            &log,
                            &format!("http listening addr={} port={}", h.addr(), h.port()),
                        );
                        Some(h)
                    }
                    Err(e) => {
                        append_log(&log, &format!("http bind failed: {e}"));
                        None
                    }
                };
                let (port, token) = handle
                    .as_ref()
                    .map_or((0, String::new()), |h| (h.port(), h.token().to_owned()));
                let info = DaemonRegistry {
                    pid: std::process::id(),
                    port,
                    token,
                    socket,
                    version: VERSION.to_owned(),
                    started_at: now_secs(),
                };
                if let Err(e) = write_registry(&registry, &info) {
                    append_log(&log, &format!("daemon.json write failed: {e}"));
                }
                let _ = http_tx.send(handle);
            });
        if let Err(e) = spawned {
            append_log(&paths.log, &format!("http spawn thread failed: {e}"));
        }
    }
    let shutdown = Rc::new(Notify::new());
    let shut = shutdown.notified();
    tokio::pin!(shut);

    drop(startup_lock);
    loop {
        tokio::select! {
            () = &mut shut => {
                append_log(&paths.log, "shutdown requested");
                break;
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok(stream) => {
                        let shutdown = shutdown.clone();
                        let log = paths.log.clone();
                        let shared = shared.clone();
                        tokio::task::spawn_local(async move {
                            handle_connection(stream, shutdown, log, shared).await;
                        });
                    }
                    Err(e) => append_log(&paths.log, &format!("accept failed: {e}")),
                }
            }
        }
    }
    // The background thread always sends (or its sender drops on
    // spawn failure, which recv reports as disconnected).
    drop(cancel_tx);
    if let Ok(Some(http)) = http_rx.recv() {
        http.stop();
    }
    crate::kernel::peer::kill_all_children();
    crate::tools::shell::kill_all_live_bash();
    shared.flush_stores();
    drop(listener);
    transport::remove_socket_file(&paths.socket);
    let _ = std::fs::remove_file(&paths.pid);
    // Remove only our own registry entry (another profile's daemon
    // may have overwritten it since we started).
    remove_registry_if_pid(&paths.registry, std::process::id());
    append_log(&paths.log, "daemon stopped");
    ExitCode::SUCCESS
}

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/server.rs"]
mod tests;
