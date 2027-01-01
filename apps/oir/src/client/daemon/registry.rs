//! Local daemon registry at `$HOME/.oir/daemon.json` (OIR-191):
//! pid / http port / token / socket / version / started_at, written
//! atomically with mode 0600 and removed on exit. With several
//! profiles (hence several daemons) the file holds the most recent
//! starter; a daemon removes it only when the recorded pid is its
//! own, so an older daemon never deletes a newer one's entry.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// One daemon's discovery record (`~/.oir/daemon.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaemonRegistry {
    pub pid: u32,
    /// Loopback HTTP port (0 when the HTTP plane failed to bind).
    pub port: u16,
    /// HTTP bearer token (empty when the HTTP plane is down).
    pub token: String,
    /// Unix socket path (named pipe name on Windows).
    pub socket: String,
    pub version: String,
    /// Seconds since the Unix epoch when the daemon started.
    pub started_at: i64,
}

/// The fixed registry path from an env map: `$HOME/.oir/daemon.json`.
/// Derived from the env map's `HOME`, never `std::env::var`, so tests
/// isolate it by pointing `HOME` at a temp dir.
pub fn registry_path_from_env(env: &BTreeMap<String, String>) -> Option<PathBuf> {
    env.get("HOME")
        .map(String::as_str)
        .filter(|v| !v.is_empty())
        .map(|home| PathBuf::from(home).join(".oir").join("daemon.json"))
}

/// Seconds since the Unix epoch (0 before the epoch).
pub fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(0))
}

/// Atomically writes `body` to `path` (temp file in the same directory +
/// rename, mode 0600 on Unix). Shared by the registry and daemon.json.
pub(crate) fn write_atomic_private(path: &Path, body: &str) -> io::Result<()> {
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("json.tmp-{}", std::process::id()));
    #[allow(unused_mut)]
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(body.as_bytes())?;
    // No sync_all: the registry is volatile discovery state and
    // stale entries are tolerated by readers (pid/socket liveness
    // is re-probed); an fsync here cost ~2ms of cold-start latency.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600));
    }
    // No post-rename chmod: the temp file was already forced to
    // 0600 above, and rename preserves its permissions.
    std::fs::rename(&tmp, path)
}

/// Atomically writes the registry (temp file in the same directory +
/// rename, mode 0600 on Unix).
pub fn write_registry(path: &Path, info: &DaemonRegistry) -> io::Result<()> {
    let body =
        serde_json::to_string(info).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    write_atomic_private(path, &body)
}

/// Reads and parses the registry, when present and well-formed.
pub fn read_registry(path: &Path) -> Option<DaemonRegistry> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Removes the registry only when it records `pid` (multi-profile
/// write/delete semantics: a daemon deletes only its own entry).
pub fn remove_registry_if_pid(path: &Path, pid: u32) {
    if let Some(info) = read_registry(path)
        && info.pid == pid
    {
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/registry.rs"]
mod tests;
