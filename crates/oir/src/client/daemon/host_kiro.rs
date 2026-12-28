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
use std::sync::{Mutex, OnceLock};

use serde_json::{Value, json};

use crate::kernel::turn::MCP_SERVER_NAME;

use super::paths::DaemonPaths;
use super::shared::Shared;

fn active_cwds() -> &'static Mutex<HashSet<PathBuf>> {
    static ACTIVE: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    ACTIVE.get_or_init(|| Mutex::new(HashSet::new()))
}

fn release(key: &Path) {
    if let Ok(mut set) = active_cwds().lock() {
        set.remove(key);
    }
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
    install(cwd, server_entry(shared, token, sid)?)
}

/// Restores `<cwd>/.kiro/settings/mcp.json` and frees the cwd on drop.
pub(crate) struct KiroMcpGuard {
    key: PathBuf,
    path: PathBuf,
    backup: Option<Vec<u8>>,
    settings_existed: bool,
    kiro_existed: bool,
}

impl Drop for KiroMcpGuard {
    fn drop(&mut self) {
        restore(&self.path, self.backup.as_deref());
        if !self.settings_existed
            && let Some(dir) = self.path.parent()
        {
            let _ = std::fs::remove_dir(dir);
        }
        if !self.kiro_existed
            && let Some(dir) = self.path.parent().and_then(Path::parent)
        {
            let _ = std::fs::remove_dir(dir);
        }
        release(&self.key);
    }
}

fn restore(path: &Path, backup: Option<&[u8]>) {
    match backup {
        Some(bytes) => {
            let _ = std::fs::write(path, bytes);
        }
        None => {
            let _ = std::fs::remove_file(path);
        }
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
    let key = std::fs::canonicalize(cwd).unwrap_or_else(|_| cwd.to_path_buf());
    {
        let mut set = active_cwds()
            .lock()
            .map_err(|_| "kiro workspace registry is poisoned".to_owned())?;
        if !set.insert(key.clone()) {
            return Err(format!(
                "another kiro host run is already active in {}: refusing to overwrite its .kiro/settings/mcp.json",
                key.display()
            ));
        }
    }
    let settings_dir = cwd.join(".kiro").join("settings");
    let path = settings_dir.join("mcp.json");
    let settings_existed = settings_dir.is_dir();
    let kiro_existed = cwd.join(".kiro").is_dir();
    let fail = |msg: String| {
        release(&key);
        msg
    };
    let backup = match std::fs::read(&path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(fail(format!(
                "cannot read kiro MCP config {}: {e}",
                path.display()
            )));
        }
    };
    let merged = merge(backup.as_deref(), server, &path).map_err(fail)?;
    let text = serde_json::to_string_pretty(&merged).map_err(|e| {
        fail(format!(
            "cannot encode kiro MCP config {}: {e}",
            path.display()
        ))
    })?;
    if let Err(e) = std::fs::create_dir_all(&settings_dir) {
        return Err(fail(format!(
            "cannot create {} for kiro MCP config: {e}",
            settings_dir.display()
        )));
    }
    if let Err(e) = std::fs::write(&path, format!("{text}\n")) {
        restore(&path, backup.as_deref());
        return Err(fail(format!(
            "cannot write kiro MCP config {}: {e}",
            path.display()
        )));
    }
    Ok(KiroMcpGuard {
        key,
        path,
        backup,
        settings_existed,
        kiro_existed,
    })
}

#[cfg(test)]
#[path = "tests/host_kiro.rs"]
mod tests;
