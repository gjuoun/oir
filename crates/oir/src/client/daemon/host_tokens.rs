//! Host-mode daemon state (OIR-157/158): a random per-host-session token
//! bound to the session id and cwd it may act for, plus the cached
//! turn-independent subagent service of each host session.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use crate::kernel::turn::HostAgentService;

/// A host-mode MCP shim token bound to the host session it may call for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HostBinding {
    pub session_id: String,
    pub cwd: PathBuf,
}

/// Daemon-wide host state (short critical sections, never awaited on).
#[derive(Default)]
pub(crate) struct HostState {
    tokens: Mutex<HashMap<String, HostBinding>>,
    agents: Mutex<HashMap<String, Arc<HostAgentService>>>,
}

impl HostState {
    /// Binds one token to its host session and cwd.
    #[allow(dead_code)] // used by the host session (OIR-160)
    pub(crate) fn bind(&self, token: String, session_id: String, cwd: PathBuf) {
        self.tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(token, HostBinding { session_id, cwd });
    }

    /// Resolves a token to its binding.
    pub(crate) fn get(&self, token: &str) -> Option<HostBinding> {
        self.tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(token)
            .cloned()
    }

    /// Drops a token when its host session ends.
    #[allow(dead_code)] // used by the host session (OIR-160)
    pub(crate) fn remove(&self, token: &str) {
        self.tokens
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(token);
    }

    /// Returns the cached subagent service of a host session.
    pub(crate) fn agent(&self, session_id: &str) -> Option<Arc<HostAgentService>> {
        self.agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .get(session_id)
            .cloned()
    }

    /// Caches a host session's subagent service.
    pub(crate) fn set_agent(&self, session_id: String, service: Arc<HostAgentService>) {
        self.agents
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(session_id, service);
    }
}

#[cfg(test)]
#[path = "tests/host_tokens.rs"]
mod tests;
