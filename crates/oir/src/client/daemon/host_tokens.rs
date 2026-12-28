//! Host-mode MCP shim tokens (OIR-157): a random per-host-session token
//! bound to the session id and cwd it may act for, so a local process
//! cannot forge host tool calls for another session.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Mutex;

/// A host-mode MCP shim token bound to the host session it may call for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostBinding {
    pub session_id: String,
    pub cwd: PathBuf,
}

/// Daemon-wide host token table (short critical sections, never awaited on).
#[derive(Default)]
pub(crate) struct HostTokens {
    map: Mutex<HashMap<String, HostBinding>>,
}

impl HostTokens {
    /// Binds one token to its host session and cwd.
    #[allow(dead_code)] // used by the host session (OIR-160)
    pub(crate) fn bind(&self, token: String, session_id: String, cwd: PathBuf) {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(token, HostBinding { session_id, cwd });
    }

    /// Resolves a token to its binding.
    pub(crate) fn get(&self, token: &str) -> Option<HostBinding> {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(token)
            .cloned()
    }

    /// Drops a token when its host session ends.
    #[allow(dead_code)] // used by the host session (OIR-160)
    pub(crate) fn remove(&self, token: &str) {
        self.map
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(token);
    }
}

#[cfg(test)]
#[path = "tests/host_tokens.rs"]
mod tests;
