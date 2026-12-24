//! Connect-or-spawn for the daemon client.

use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use tokio::net::UnixStream;

use super::paths::DaemonPaths;

pub(crate) const POLL_INTERVAL: Duration = Duration::from_millis(25);
pub(crate) const READY_TIMEOUT: Duration = Duration::from_secs(5);

/// Connects to the daemon, detaching a fresh daemon when none is listening.
pub(crate) async fn connect_or_spawn(paths: &DaemonPaths) -> Result<UnixStream, String> {
    if let Ok(stream) = UnixStream::connect(&paths.socket).await {
        return Ok(stream);
    }
    spawn_daemon()?;
    wait_ready(&paths.socket).await
}

/// Detaches the current executable as oir __daemon in its own process group.
pub(crate) fn spawn_daemon() -> Result<(), String> {
    let exe =
        std::env::current_exe().map_err(|e| format!("failed to locate oir executable: {e}"))?;
    Command::new(exe)
        .arg("__daemon")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to start daemon: {e}"))?;
    Ok(())
}

/// Polls until the daemon accepts a connection (25 ms interval, 5 s cap).
pub(crate) async fn wait_ready(socket: &Path) -> Result<UnixStream, String> {
    let start = tokio::time::Instant::now();
    loop {
        match UnixStream::connect(socket).await {
            Ok(stream) => return Ok(stream),
            Err(e) => {
                if start.elapsed() >= READY_TIMEOUT {
                    return Err(format!(
                        "daemon did not become ready within {}s: {e}",
                        READY_TIMEOUT.as_secs()
                    ));
                }
                tokio::time::sleep(POLL_INTERVAL).await;
            }
        }
    }
}
