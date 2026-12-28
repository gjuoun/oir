//! Kiro (v3) host-mode MCP registration.
//!
//! kiro v3 drops stdio entries passed directly in ACP `mcpServers`
//! (its advertised `mcpCapabilities` are only http/sse), but an ACP
//! session loads stdio servers from the workspace config
//! `<cwd>/.kiro/settings/mcp.json`. So for a kiro host run we register
//! the `oir mcp-serve` shim there instead and pass `mcpServers: []`:
//! merge `mcpServers.oir` (command/args/env) into that file before the
//! session starts and restore the original bytes (or absence) when the
//! run ends. The env carries a per-run host token, so the file is
//! rewritten at the start of every run, including resume runs.
//!
//! One `oir` entry per cwd means two concurrent kiro host runs in the
//! same cwd would overwrite each other's token: the second install
//! fails instead of silently clobbering the first.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, PoisonError};

use serde_json::{Value, json};

use crate::kernel::turn::MCP_SERVER_NAME;

use super::host_kiro_fs::{self as fs, Existing};
use super::paths::DaemonPaths;
use super::shared::Shared;

fn active_cwds() -> &'static Mutex<HashSet<PathBuf>> {
    static ACTIVE: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

fn release(key: &Path) {
    active_cwds()
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(key);
}

/// True when the template command forces `--workspace-trust untrusted`,
/// under which kiro will not load workspace MCP servers at all.
pub(crate) fn workspace_untrusted(command: &[String]) -> bool {
    command
        .windows(2)
        .any(|w| w[0] == "--workspace-trust" && w[1] == "untrusted")
        || command
            .iter()
            .any(|a| a.strip_prefix("--workspace-trust=") == Some("untrusted"))
}

/// The workspace `mcpServers.oir` value spawning `oir mcp-serve` for
/// this host session (the server name is the map key, not a field).
pub(crate) fn server_entry(shared: &Shared, token: &str, sid: &str) -> Result<Value, String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot locate the oir executable for mcp-serve: {e}"))?;
    let socket = DaemonPaths::from_env(shared.process_env()).socket;
    Ok(json!({
        "command": exe.to_string_lossy(),
        "args": ["mcp-serve"],
        "env": {
            "OIR_DAEMON_SOCKET": socket.to_string_lossy(),
            "OIR_HOST_TOKEN": token,
            "OIR_HOST_SESSION": sid,
        }
    }))
}

/// Prepares the workspace MCP config for one kiro host run: rejects an
/// untrusted template command, then installs the shim entry.
pub(crate) fn prepare(
    shared: &Shared,
    token: &str,
    sid: &str,
    cwd: &Path,
    template_name: &str,
    command: &[String],
) -> Result<KiroMcpGuard, String> {
    if workspace_untrusted(command) {
        return Err(format!(
            "host {template_name}: --workspace-trust untrusted prevents kiro from loading <cwd>/.kiro/settings/mcp.json, so the oir MCP delegation tools would be unavailable; remove that flag from the template command"
        ));
    }
    let mut guard = install(cwd, server_entry(shared, token, sid)?)?;
    guard.log_path = Some(DaemonPaths::from_env(shared.process_env()).log);
    Ok(guard)
}

/// Restores `<cwd>/.kiro/settings/mcp.json` and frees the cwd on drop.
pub(crate) struct KiroMcpGuard {
    key: PathBuf,
    path: PathBuf,
    backup: Option<Existing>,
    settings_existed: bool,
    kiro_existed: bool,
    /// Daemon log file for restore failures (the daemon runs with
    /// stderr on /dev/null, so eprintln would be lost).
    log_path: Option<PathBuf>,
}

impl Drop for KiroMcpGuard {
    fn drop(&mut self) {
        if let Err(e) = restore(&self.path, self.backup.as_ref()) {
            let message = format!(
                "oir: failed to restore kiro MCP config {}: {e}",
                self.path.display()
            );
            match &self.log_path {
                Some(log) => super::server::append_log(log, &message),
                None => eprintln!("{message}"),
            }
        }
        fs::cleanup_dirs(&self.path, self.settings_existed, self.kiro_existed);
        release(&self.key);
    }
}

fn restore(path: &Path, backup: Option<&Existing>) -> Result<(), String> {
    let cwd = path
        .parent()
        .and_then(Path::parent)
        .and_then(Path::parent)
        .ok_or_else(|| "config path has no workspace directory".to_owned())?;
    // Refuse to write through a .kiro/settings directory swapped for a
    // symlink while the run was active.
    fs::check_parent_dirs(cwd)?;
    match backup {
        Some(existing) => fs::write_atomic(path, &existing.bytes, existing.mode),
        None => remove_created(path),
    }
}

fn remove_created(path: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() || meta.file_type().is_symlink() => {
            std::fs::remove_file(path).map_err(|e| format!("{e}"))
        }
        Ok(_) => Err(format!(
            "{} is not a regular file; refusing to remove it",
            path.display()
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{e}")),
    }
}

fn merge(backup: Option<&[u8]>, server: Value, path: &Path) -> Result<Value, String> {
    let mut root: Value = match backup {
        None => json!({}),
        Some(bytes) => serde_json::from_slice(bytes).map_err(|e| {
            format!(
                "cannot install kiro MCP config {}: existing file is invalid JSON ({e}); refusing to overwrite it",
                path.display()
            )
        })?,
    };
    let Some(obj) = root.as_object_mut() else {
        return Err(format!(
            "cannot install kiro MCP config {}: existing file is not a JSON object; refusing to overwrite it",
            path.display()
        ));
    };
    let servers = obj
        .entry("mcpServers".to_owned())
        .or_insert_with(|| json!({}));
    if servers.is_null() {
        *servers = json!({});
    }
    let Some(servers) = servers.as_object_mut() else {
        return Err(format!(
            "cannot install kiro MCP config {}: existing \"mcpServers\" is not an object; refusing to overwrite it",
            path.display()
        ));
    };
    servers.insert(MCP_SERVER_NAME.to_owned(), server);
    Ok(root)
}

/// Merges the `oir` server into `<cwd>/.kiro/settings/mcp.json`,
/// keeping the guard that restores the original file on drop. Fails
/// when another kiro host run is active in the same cwd.
pub(crate) fn install(cwd: &Path, server: Value) -> Result<KiroMcpGuard, String> {
    if !std::fs::metadata(cwd).is_ok_and(|meta| meta.is_dir()) {
        return Err(format!(
            "cannot install kiro MCP config: cwd {} does not exist or is not a directory",
            cwd.display()
        ));
    }
    let key = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    {
        let mut set = active_cwds().lock().unwrap_or_else(PoisonError::into_inner);
        if !set.insert(key.clone()) {
            return Err(format!(
                "another kiro host run is already active in {}: refusing to overwrite its .kiro/settings/mcp.json",
                key.display()
            ));
        }
    }
    let kiro_dir = cwd.join(".kiro");
    let settings_dir = kiro_dir.join("settings");
    let path = settings_dir.join("mcp.json");
    let settings_existed = fs::real_dir(&settings_dir);
    let kiro_existed = fs::real_dir(&kiro_dir);
    // Before any directory is created only the cwd lock must be freed:
    // a symlinked .kiro must never be touched by cleanup.
    let early = |msg: String| -> String {
        release(&key);
        msg
    };
    fs::check_parent_dirs(cwd).map_err(&early)?;
    let backup = fs::read_existing(&path).map_err(&early)?;
    let merged =
        merge(backup.as_ref().map(|b| b.bytes.as_slice()), server, &path).map_err(&early)?;
    let text = serde_json::to_string_pretty(&merged).map_err(|e| {
        early(format!(
            "cannot encode kiro MCP config {}: {e}",
            path.display()
        ))
    })?;
    let late = |msg: String| -> String {
        fs::cleanup_dirs(&path, settings_existed, kiro_existed);
        release(&key);
        msg
    };
    if !kiro_existed {
        fs::create_private_dir(&kiro_dir).map_err(&late)?;
    }
    if !settings_existed {
        fs::create_private_dir(&settings_dir).map_err(&late)?;
    }
    fs::write_atomic(&path, format!("{text}\n").as_bytes(), 0o600).map_err(&late)?;
    Ok(KiroMcpGuard {
        key,
        path,
        backup,
        settings_existed,
        kiro_existed,
        log_path: None,
    })
}

#[cfg(test)]
#[path = "tests/host_kiro.rs"]
mod tests;

#[cfg(test)]
#[path = "tests/host_kiro_fs.rs"]
mod tests_fs;

#[cfg(test)]
#[path = "tests/host_kiro_guard.rs"]
mod tests_guard;
