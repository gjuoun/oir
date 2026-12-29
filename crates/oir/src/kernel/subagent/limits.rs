use crate::kernel::config::{Config, Subagents};

use super::error::SubagentError;

/// Spawn limits derived from config (subagent_max_parallel).
/// Subagents cannot nest (OIR-175 rule 14): only the root (depth 0)
/// may spawn; every deeper caller is rejected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_parallel: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self::from_parts(6)
    }
}

impl Limits {
    pub fn from_parts(max_parallel: u32) -> Limits {
        Limits {
            max_parallel: max_parallel.max(1),
        }
    }

    pub fn from_config(cfg: &Config) -> Limits {
        Self::from_parts(cfg.subagent_max_parallel)
    }

    /// Whether a caller at depth may spawn at all: only the root
    /// (depth 0). Subagents cannot be disabled, so `mode`
    /// (`on`/`explicit`) does not affect spawn rights.
    pub fn can_spawn(self, _mode: Subagents, depth: u8) -> bool {
        depth == 0
    }

    /// Validate one spawn. caller_may_spawn is true for the root and
    /// for children whose profile sets spawn: true.
    pub fn check_spawn(
        self,
        _mode: Subagents,
        depth: u8,
        caller_may_spawn: bool,
    ) -> Result<(), SubagentError> {
        if depth > 0 || !caller_may_spawn {
            return Err(SubagentError::NotAllowedToSpawn);
        }
        Ok(())
    }
}
