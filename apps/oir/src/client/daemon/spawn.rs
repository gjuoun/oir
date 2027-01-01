//! Connect-or-spawn for the daemon client.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use super::paths::DaemonPaths;
use super::registry::{DaemonRegistry, read_registry};
use super::transport::{self, ClientStream};
use crate::kernel::config;

pub(super) const INITIAL_POLL_INTERVAL: Duration = Duration::from_micros(200);
const MAX_POLL_INTERVAL: Duration = Duration::from_millis(5);
pub(crate) const READY_TIMEOUT: Duration = Duration::from_secs(5);
const HTTP_FILE_GRACE: Duration = Duration::from_millis(300);
/// Delay before an eager daemon starts the loopback HTTP plane and the
/// registry write; lazy daemons start them immediately.
pub(crate) const HTTP_PLANE_DELAY: Duration = Duration::from_millis(50);
pub(crate) const STOP_TIMEOUT: Duration = Duration::from_secs(5);

/// Next adaptive poll delay: doubles from 200 µs up to the 5 ms cap.
pub(super) fn next_poll(current: Duration) -> Duration {
    (current * 2).min(MAX_POLL_INTERVAL)
}

/// True only for the exact value "1": an exported OIR_DAEMON_EAGER=0 (or
/// any other value) never selects eager preload.
pub(crate) fn eager_enabled(value: Option<&std::ffi::OsStr>) -> bool {
    value == Some(std::ffi::OsStr::new("1"))
}

/// Whether this daemon process was spawned eager by a waiting client.
pub(crate) fn daemon_eager() -> bool {
    eager_enabled(std::env::var_os("OIR_DAEMON_EAGER").as_deref())
}

/// Waits out the eager HTTP-plane deferral; true means an early shutdown
/// cancelled the plane. Lazy daemons return immediately and leave any
/// pending cancel untouched.
pub(crate) fn wait_http_deferral(cancel_rx: &std::sync::mpsc::Receiver<()>, eager: bool) -> bool {
    if !eager {
        return false;
    }
    !matches!(
        cancel_rx.recv_timeout(HTTP_PLANE_DELAY),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
    )
}

/// Applies the child env: an inherited OIR_DAEMON_EAGER never leaks (only
/// eager children get "1"), and OIR_PROFILE is injected only when the
/// inherited env would resolve a different profile than the daemon paths.
fn apply_spawn_env(
    command: &mut Command,
    paths: &DaemonPaths,
    eager: bool,
    inherited: &BTreeMap<String, String>,
) {
    command.env_remove("OIR_DAEMON_EAGER");
    if eager {
        command.env("OIR_DAEMON_EAGER", "1");
    }
    let resolved = config::profile_from_env(inherited, None);
    if resolved.ok().as_deref() != Some(paths.profile.as_str()) {
        command.env("OIR_PROFILE", &paths.profile);
    }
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
    spawn_daemon_with(paths, true)
}

/// `eager` marks the child as spawned by a waiting client (it preloads
/// the config, bundle and default store while that client connects);
/// `serve start` passes false so an idle daemon stays lazy.
fn spawn_daemon_with(paths: &DaemonPaths, eager: bool) -> Result<(), String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("failed to locate oir executable: {e}"))?;
    let mut command = Command::new(exe);
    command.arg("__daemon");
    let inherited: BTreeMap<String, String> = std::env::vars().collect();
    apply_spawn_env(&mut command, paths, eager, &inherited);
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

/// Spawns the daemon unless its socket file already exists (a live or
/// stale endpoint; `connect_or_spawn` sorts out which). Existence
/// only — a probe connection would be consumed as a request by
/// whoever listens. Returns true when spawned: the caller then goes
/// straight to `wait_ready` instead of probing (and possibly
/// double-spawning) again.
pub(crate) fn spawn_if_absent(paths: &DaemonPaths) -> bool {
    if paths.socket.exists() {
        return false;
    }
    spawn_daemon(paths).is_ok()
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
    spawn_daemon_with(paths, false)?;
    drop(wait_ready(&paths.socket).await?);
    let pid = wait_pid(paths).await;
    // The daemon spawns its HTTP plane and daemon.json on a
    // background thread overlapping first-request handling; poll
    // briefly for the file so serve-start keeps its contract
    // (daemon.json present on return). Bounded and non-fatal: when
    // the HTTP plane cannot bind the file never appears.
    let daemon_json = paths.dir.join("daemon.json");
    let grace = tokio::time::Instant::now();
    while !daemon_json.exists() && grace.elapsed() < HTTP_FILE_GRACE {
        tokio::time::sleep(Duration::from_micros(200)).await;
    }
    Ok(StartOutcome::Started { pid })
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

const FAST_POLL_WINDOW: Duration = Duration::from_millis(4);
const FAST_POLL_INTERVAL: Duration = Duration::from_micros(50);

/// Polls until the daemon accepts a connection (5 s cap). The first
/// few milliseconds use a tight 50µs blocking-sleep loop: the daemon
/// binds its listening socket (~1ms after spawn, well before it
/// accepts), and tokio's timer granularity (1ms) would otherwise
/// detect readiness up to several ms late. After the fast window,
/// falls back to the adaptive 200µs–5ms tokio sleep.
pub(crate) async fn wait_ready(socket: &Path) -> Result<ClientStream, String> {
    let start = tokio::time::Instant::now();
    let mut poll = INITIAL_POLL_INTERVAL;
    loop {
        match transport::connect(socket).await {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                let elapsed = start.elapsed();
                if elapsed >= READY_TIMEOUT {
                    return Err(format!(
                        "daemon did not become ready within {}s: {e}",
                        READY_TIMEOUT.as_secs()
                    ));
                }
                if elapsed < FAST_POLL_WINDOW {
                    // Blocking sleep is deliberate: this client process
                    // has no other work queued while it waits for its
                    // own freshly spawned daemon.
                    std::thread::sleep(FAST_POLL_INTERVAL);
                } else {
                    tokio::time::sleep(poll).await;
                    poll = next_poll(poll);
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/serve.rs"]
mod tests;
