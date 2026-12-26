//! Daemon socket/pid/log paths derived from the config dir.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::kernel::config::config_dir_from;

/// Conservative sun_path budget (macOS sun_path is 104 bytes incl. NUL).
pub const MAX_SOCKET_PATH_BYTES: usize = 100;

/// Paths for one daemon instance (per config dir).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DaemonPaths {
    pub dir: PathBuf,
    pub socket: PathBuf,
    pub pid: PathBuf,
    pub log: PathBuf,
    pub lock: PathBuf,
}

impl DaemonPaths {
    /// Resolves daemon paths from an env map (same config dir resolution
    /// as config::load).
    pub fn from_env(env: &BTreeMap<String, String>) -> Self {
        let dir = config_dir_from(env).unwrap_or_else(|| std::env::temp_dir().join("oir"));
        Self::for_dir(&dir)
    }

    /// Derives daemon paths for a config dir: daemon.sock/pid/log in the
    /// dir, with a /tmp hash fallback for sockets over the path limit.
    pub fn for_dir(dir: &Path) -> Self {
        DaemonPaths {
            dir: dir.to_path_buf(),
            socket: socket_path(dir),
            pid: dir.join("daemon.pid"),
            log: dir.join("daemon.log"),
            lock: dir.join("daemon.lock"),
        }
    }
}

/// Socket path: dir/daemon.sock when short enough, else /tmp/oir-<hash>.sock.
/// On Windows there is no socket file: the endpoint is a named pipe
/// `\\.\pipe\oir-<hash>` derived from the config dir (same hash as the
/// Unix long-path fallback), so `socket` is a pipe name, not a path.
pub fn socket_path(dir: &Path) -> PathBuf {
    #[cfg(windows)]
    return PathBuf::from(format!(r"\\.\pipe\oir-{}", hash_hex(dir)));
    #[cfg(not(windows))]
    {
        let candidate = dir.join("daemon.sock");
        if candidate.as_os_str().len() <= MAX_SOCKET_PATH_BYTES {
            return candidate;
        }
        hash_socket_path(dir)
    }
}

/// First 6 bytes of the config-dir SHA-256 as 12 hex chars; deterministic
/// per dir so client and daemon derive the same endpoint.
fn hash_hex(dir: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(dir.as_os_str().as_encoded_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(12);
    for byte in digest.iter().take(6) {
        use std::fmt::Write as _;
        let _ = write!(&mut hex, "{byte:02x}");
    }
    hex
}

/// Deterministic /tmp fallback socket path for long config dirs.
pub fn hash_socket_path(dir: &Path) -> PathBuf {
    PathBuf::from("/tmp").join(format!("oir-{}.sock", hash_hex(dir)))
}

#[cfg(test)]
#[path = "tests/paths.rs"]
mod tests;
