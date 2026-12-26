//! Daemon server: Unix-socket JSON-lines server that stays resident until
//! a client sends the shutdown request.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;

use tokio::net::{UnixListener, UnixStream};
use tokio::sync::Notify;

use crate::kernel::config;

use super::connection::handle_connection;
use super::paths::DaemonPaths;
use super::proto::VERSION;
use super::shared::Shared;

const MAX_LOG_BYTES: u64 = 1 << 20;
const BIND_RETRIES: usize = 3;

/// Result of binding the daemon socket.
pub(crate) enum BindOutcome {
    Bound(UnixListener),
    AlreadyRunning,
}

/// Binds the socket, detecting an already-live daemon or replacing a
/// stale socket file left by a crashed daemon.
pub(crate) async fn bind_with_stale(path: &Path) -> std::io::Result<BindOutcome> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut last = None;
    for _ in 0..BIND_RETRIES {
        match UnixListener::bind(path) {
            Ok(listener) => return Ok(BindOutcome::Bound(listener)),
            Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
                if UnixStream::connect(path).await.is_ok() {
                    return Ok(BindOutcome::AlreadyRunning);
                }
                let _ = std::fs::remove_file(path);
                last = Some(err);
            }
            Err(err) => return Err(err),
        }
    }
    Err(last.unwrap_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::AddrInUse, "daemon socket bind failed")
    }))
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
    let listener = match bind_with_stale(&paths.socket).await {
        Ok(BindOutcome::Bound(listener)) => listener,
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
    let shared = Arc::new(Shared::default());
    warm_shared(&shared, &env);
    if let Err(e) = std::fs::write(&paths.pid, format!("{}\n", std::process::id())) {
        append_log(&paths.log, &format!("pid write failed: {e}"));
        let _ = std::fs::remove_file(&paths.socket);
        return ExitCode::from(1);
    }
    let shutdown = Rc::new(Notify::new());
    let shut = shutdown.notified();
    tokio::pin!(shut);
    append_log(&paths.log, "daemon ready");
    loop {
        tokio::select! {
            () = &mut shut => {
                append_log(&paths.log, "shutdown requested");
                break;
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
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
    shared.flush_stores();
    drop(listener);
    let _ = std::fs::remove_file(&paths.socket);
    let _ = std::fs::remove_file(&paths.pid);
    append_log(&paths.log, "daemon stopped");
    ExitCode::SUCCESS
}

/// Pre-builds only the shared prompt bundle before the first session.
/// (SZ-3: the discarded `:memory:` store open and the codemode warm-up
/// runs used to churn the allocator here; both are gone — the bundle
/// itself is retained live state every session shares.)
fn warm_shared(shared: &Shared, env: &BTreeMap<String, String>) {
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    let overrides = config::CliOverrides::default();
    let Ok(cfg) = shared.config(&cwd, &overrides, env) else {
        return;
    };
    shared.warm(&cfg, env);
}

#[cfg(test)]
#[path = "tests/server.rs"]
mod tests;
