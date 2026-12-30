//! Daemon server: Unix-socket JSON-lines server that stays resident until
//! a client sends the shutdown request.

use std::collections::BTreeMap;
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
    let Ok(rt) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return ExitCode::from(1);
    };
    let local = tokio::task::LocalSet::new();
    rt.block_on(local.run_until(run_daemon()))
}

async fn run_daemon() -> ExitCode {
    let env: BTreeMap<String, String> = std::env::vars().collect();
    let paths = DaemonPaths::from_env(&env);
    if std::fs::create_dir_all(&paths.dir).is_err() {
        return ExitCode::from(1);
    }
    let (mut listener, startup_lock) = match bind_with_stale(&paths).await {
        Ok(BindOutcome::Bound { listener, lock }) => (listener, lock),
        Ok(BindOutcome::AlreadyRunning) => return ExitCode::SUCCESS,
        Err(e) => {
            append_log(&paths.log, &format!("bind failed: {e}"));
            return ExitCode::from(1);
        }
    };
    truncate_large_log(&paths.log);
    append_log(
        &paths.log,
        &format!(
            "daemon starting pid={} version={VERSION}",
            std::process::id()
        ),
    );
    // No TLS/codemode warm-up at startup (SZ-3): both build lazily on
    // first use, so an idle daemon neither retains the root store or
    // pristine QuickJS sandboxes nor fragments the malloc zone with
    // transient warm-up allocations.
    // No config/bundle warm at startup (SU-3): config, prompt bundle and
    // AGENTS.md project context build lazily on the first request, so an
    // idle daemon never retains a large AGENTS.md in RSS.
    let shared = Arc::new(Shared::default());
    if let Err(e) = std::fs::write(&paths.pid, format!("{}\n", std::process::id())) {
        append_log(&paths.log, &format!("pid write failed: {e}"));
        transport::remove_socket_file(&paths.socket);
        return ExitCode::from(1);
    }
    // Loopback HTTP plane on its own runtime thread (axum futures are
    // Send; this daemon stays current-thread + LocalSet). Failure to
    // bind HTTP must not take the socket daemon down with it.
    let mut http_handle: Option<HttpHandle> = {
        let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
        match spawn_for_daemon(
            &shared,
            cwd,
            shared.process_env().clone(),
            Some(paths.dir.join("daemon.json")),
        ) {
            Ok(h) => {
                append_log(
                    &paths.log,
                    &format!("http listening addr={} port={}", h.addr(), h.port()),
                );
                Some(h)
            }
            Err(e) => {
                append_log(&paths.log, &format!("http bind failed: {e}"));
                None
            }
        }
    };
    // Global discovery registry (~/.oir/daemon.json): pid/port/token/
    // socket/version/started_at, 0600 atomic write. A failure here is
    // logged, not fatal: the socket daemon still serves clients.
    {
        let (port, token) = http_handle
            .as_ref()
            .map_or((0, String::new()), |h| (h.port(), h.token().to_owned()));
        let info = DaemonRegistry {
            pid: std::process::id(),
            port,
            token,
            socket: paths.socket.display().to_string(),
            version: VERSION.to_owned(),
            started_at: now_secs(),
        };
        if let Err(e) = write_registry(&paths.registry, &info) {
            append_log(&paths.log, &format!("daemon.json write failed: {e}"));
        }
    }
    let shutdown = Rc::new(Notify::new());
    let shut = shutdown.notified();
    tokio::pin!(shut);
    append_log(&paths.log, "daemon ready");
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
    if let Some(http) = http_handle.take() {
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
#[path = "tests/server.rs"]
mod tests;
