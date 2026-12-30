//! Connect-or-spawn for the daemon client.

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::paths::DaemonPaths;
use super::registry::{DaemonRegistry, read_registry};
use super::transport::{self, ClientStream};

pub(super) const INITIAL_POLL_INTERVAL: Duration = Duration::from_micros(200);
const MAX_POLL_INTERVAL: Duration = Duration::from_millis(5);
pub(crate) const READY_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Next adaptive poll delay: doubles from 200 µs up to the 5 ms cap.
pub(super) fn next_poll(current: Duration) -> Duration {
    (current * 2).min(MAX_POLL_INTERVAL)
}

/// Connects to the daemon, detaching a fresh daemon when none is listening.
pub(crate) async fn connect_or_spawn(paths: &DaemonPaths) -> Result<ClientStream, String> {
    if let Ok(stream) = transport::connect(&paths.socket).await {
        return Ok(stream);
    }
    spawn_daemon(paths)?;
    wait_ready(&paths.socket).await
}

/// Detaches the current executable as oir __daemon in its own process group.
/// The profile is propagated via `OIR_PROFILE` so the daemon derives
/// the same config dir even when `--profile` was only a CLI flag.
pub(crate) fn spawn_daemon(paths: &DaemonPaths) -> Result<(), String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("failed to locate oir executable: {e}"))?;
    let mut command = Command::new(exe);
    command.arg("__daemon").env("OIR_PROFILE", &paths.profile);
    // Detach into its own process group (Unix) / process group via
    // CREATE_NEW_PROCESS_GROUP (Windows) so terminal Ctrl-C and job
    // teardown of the client never take the daemon with them.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0200);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to start daemon: {e}"))?;
    Ok(())
}

/// Reads the daemon pid file, when one was written.
pub(crate) fn read_pid(paths: &DaemonPaths) -> Option<u32> {
    std::fs::read_to_string(&paths.pid)
        .ok()
        .and_then(|text| text.trim().parse().ok())
}

/// Snapshot of the daemon's running state.
pub(crate) struct DaemonStatus {
    pub running: bool,
    pub pid: Option<u32>,
    /// The `~/.oir/daemon.json` entry, when present.
    pub registry: Option<DaemonRegistry>,
}

/// Probes the daemon socket: a successful connect means it is running.
pub(crate) async fn status(paths: &DaemonPaths) -> DaemonStatus {
    let registry = read_registry(&paths.registry);
    if transport::connect(&paths.socket).await.is_ok() {
        return DaemonStatus {
            running: true,
            pid: read_pid(paths).or_else(|| registry.as_ref().map(|r| r.pid)),
            registry,
        };
    }
    DaemonStatus {
        running: false,
        pid: None,
        registry,
    }
}

/// Outcome of `serve start`: a fresh daemon or one already listening.
pub(crate) enum StartOutcome {
    Started { pid: Option<u32> },
    AlreadyRunning { pid: Option<u32> },
}

/// Starts the daemon (or reports the live one) and waits until it is ready.
pub(crate) async fn start(paths: &DaemonPaths) -> Result<StartOutcome, String> {
    if transport::connect(&paths.socket).await.is_ok() {
        return Ok(StartOutcome::AlreadyRunning {
            pid: read_pid(paths),
        });
    }
    spawn_daemon(paths)?;
    drop(wait_ready(&paths.socket).await?);
    Ok(StartOutcome::Started {
        pid: wait_pid(paths).await,
    })
}

/// Polls for the pid file the daemon writes right before it accepts.
async fn wait_pid(paths: &DaemonPaths) -> Option<u32> {
    let start = tokio::time::Instant::now();
    let mut poll = INITIAL_POLL_INTERVAL;
    loop {
        if let Some(pid) = read_pid(paths) {
            return Some(pid);
        }
        if start.elapsed() >= READY_TIMEOUT {
            return None;
        }
        tokio::time::sleep(poll).await;
        poll = next_poll(poll);
    }
}

/// Waits until the daemon stops accepting and removes its pid file
/// (and its own `daemon.json` registry entry).
pub(crate) async fn wait_gone(paths: &DaemonPaths) -> Result<(), String> {
    let start = tokio::time::Instant::now();
    let mut poll = INITIAL_POLL_INTERVAL;
    let initial_registry_pid = read_registry(&paths.registry).map(|r| r.pid);
    loop {
        let socket_gone = transport::connect(&paths.socket).await.is_err();
        let registry_gone = match read_registry(&paths.registry) {
            None => true,
            Some(info) => Some(info.pid) != initial_registry_pid,
        };
        if socket_gone && !paths.pid.exists() && registry_gone {
            return Ok(());
        }
        if start.elapsed() >= STOP_TIMEOUT {
            return Err(format!(
                "daemon did not stop within {}s",
                STOP_TIMEOUT.as_secs()
            ));
        }
        tokio::time::sleep(poll).await;
        poll = next_poll(poll);
    }
}

/// Polls until the daemon accepts a connection (adaptive 200µs–5ms interval, 5 s cap).
pub(crate) async fn wait_ready(socket: &Path) -> Result<ClientStream, String> {
    let start = tokio::time::Instant::now();
    let mut poll = INITIAL_POLL_INTERVAL;
    loop {
        match transport::connect(socket).await {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                if start.elapsed() >= READY_TIMEOUT {
                    return Err(format!(
                        "daemon did not become ready within {}s: {e}",
                        READY_TIMEOUT.as_secs()
                    ));
                }
                tokio::time::sleep(poll).await;
                poll = next_poll(poll);
            }
        }
    }
}

#[cfg(test)]
#[path = "tests/serve.rs"]
mod tests;
