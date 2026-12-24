//! Daemon server: Unix-socket JSON-lines server with an idle supervisor.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::unix::{OwnedReadHalf, OwnedWriteHalf};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::{Notify, mpsc};

use crate::client::cli::PromptParts;
use crate::kernel::config;

use super::idle::{IdleTracker, idle_ms_from_map, wait_idle};
use super::paths::DaemonPaths;
use super::proto::{self, ErrorKind, Line, Request, VERSION};
use super::session::run_session;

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
    let (idle_ms, warning) = idle_ms_from_map(&env);
    if let Some(warning) = warning {
        append_log(&paths.log, &warning);
    }
    if let Err(e) = crate::kernel::transport::warm_client() {
        append_log(&paths.log, &format!("http client warmup failed: {e}"));
    }
    warm_shared(&env);
    if let Err(e) = std::fs::write(&paths.pid, format!("{}\n", std::process::id())) {
        append_log(&paths.log, &format!("pid write failed: {e}"));
        let _ = std::fs::remove_file(&paths.socket);
        return ExitCode::from(1);
    }
    let tracker = Arc::new(IdleTracker::new());
    let shutdown = Rc::new(Notify::new());
    let idle = wait_idle(&tracker, Duration::from_millis(idle_ms));
    tokio::pin!(idle);
    let shut = shutdown.notified();
    tokio::pin!(shut);
    append_log(&paths.log, &format!("daemon ready idle_ms={idle_ms}"));
    loop {
        tokio::select! {
            () = &mut idle => {
                append_log(&paths.log, "idle exit");
                break;
            }
            () = &mut shut => {
                append_log(&paths.log, "shutdown requested");
                break;
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok((stream, _)) => {
                        let tracker = tracker.clone();
                        let shutdown = shutdown.clone();
                        let log = paths.log.clone();
                        tokio::task::spawn_local(async move {
                            handle_connection(stream, tracker, shutdown, log).await;
                        });
                    }
                    Err(e) => append_log(&paths.log, &format!("accept failed: {e}")),
                }
            }
        }
    }
    drop(listener);
    let _ = std::fs::remove_file(&paths.socket);
    let _ = std::fs::remove_file(&paths.pid);
    append_log(&paths.log, "daemon stopped");
    ExitCode::SUCCESS
}

/// Pre-initializes shared process resources before the first session so the
/// daemon baseline already covers one-time allocations (not per-session cost).
fn warm_shared(env: &BTreeMap<String, String>) {
    let Ok(cwd) = std::env::current_dir() else {
        return;
    };
    let overrides = config::CliOverrides::default();
    let Ok(cfg) = config::load_with(&cwd, &overrides, env) else {
        return;
    };
    let _ = crate::kernel::store::Store::open(":memory:");
    let reg = crate::client::cli::load_skills(&cfg);
    let dir = config::config_dir_from(env);
    let _ = crate::kernel::commands::CommandSet::load(dir.as_deref(), &cwd);
    let home = std::env::var_os("HOME").map_or_default(std::path::PathBuf::from);
    let sys = crate::kernel::agent::system_prompt_with_skills(&reg.prompt_section(&cwd, &home));
    let _ = crate::kernel::dispatch::load_gate_ctx(&cwd, cfg.mode);
    let _ = crate::tools::specs();
    let _ = crate::kernel::agent::tool_defs();
    let _ = serde_json::to_string(&sys);
}

/// Resolves when the client closes its side of the socket.
async fn wait_disconnect(reader: &mut BufReader<OwnedReadHalf>) {
    let mut buf = [0u8; 64];
    while matches!(reader.read(&mut buf).await, Ok(n) if n > 0) {}
}

async fn send_line(writer: &mut OwnedWriteHalf, line: &Line) -> std::io::Result<()> {
    let encoded = proto::encode_line(line).map_err(std::io::Error::other)?;
    writer.write_all(encoded.as_bytes()).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

async fn handle_connection(
    stream: UnixStream,
    tracker: Arc<IdleTracker>,
    shutdown: Rc<Notify>,
    log_path: PathBuf,
) {
    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    match reader.read_line(&mut line).await {
        Ok(0) | Err(_) => return,
        Ok(_) => {}
    }
    let request = match proto::decode_request(line.trim_end()) {
        Ok(request) => request,
        Err(e) => {
            let _ = send_line(
                &mut write_half,
                &Line::Error {
                    kind: ErrorKind::Config,
                    message: format!("invalid request: {e}"),
                },
            )
            .await;
            return;
        }
    };
    let Request::Run {
        version,
        cwd,
        overrides,
        prompt,
        env,
    } = request;
    if version != VERSION {
        let message = format!("daemon version {VERSION} does not match client version {version}");
        append_log(&log_path, &format!("version mismatch: {message}"));
        let _ = send_line(
            &mut write_half,
            &Line::Error {
                kind: ErrorKind::VersionMismatch,
                message,
            },
        )
        .await;
        shutdown.notify_one();
        return;
    }
    let _guard = tracker.enter();
    let cfg = match config::load_with(Path::new(&cwd), &overrides.to_cli(), &env) {
        Ok(cfg) => cfg,
        Err(e) => {
            let _ = send_line(
                &mut write_half,
                &Line::Error {
                    kind: ErrorKind::Config,
                    message: e.to_string(),
                },
            )
            .await;
            return;
        }
    };
    let prompt = PromptParts {
        prefix: prompt.prefix,
        base: prompt.base,
    };
    let (tx, mut rx) = mpsc::unbounded_channel::<Line>();
    let writer = tokio::task::spawn_local(async move {
        while let Some(line) = rx.recv().await {
            if send_line(&mut write_half, &line).await.is_err() {
                break;
            }
        }
    });
    let mut emit = {
        let tx = tx;
        move |line: Line| {
            let _ = tx.send(line);
        }
    };
    {
        let session = run_session(&cfg, &prompt, &mut emit);
        tokio::pin!(session);
        let closed = wait_disconnect(&mut reader);
        tokio::pin!(closed);
        tokio::select! {
            () = &mut session => {}
            () = &mut closed => append_log(&log_path, "client disconnected; session aborted"),
        }
    }
    drop(emit);
    let _ = writer.await;
}

#[cfg(test)]
#[path = "tests/server.rs"]
mod tests;
