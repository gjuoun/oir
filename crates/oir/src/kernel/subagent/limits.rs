use crate::kernel::config::{Config, Subagents};

use super::error::SubagentError;

/// Spawn limits derived from config (subagent_max_parallel /
/// subagent_max_depth).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub max_parallel: u32,
    pub max_depth: u8,
}

impl Default for Limits {
    fn default() -> Self {
        Self::from_parts(6, 1)
    }
}

impl Limits {
    pub fn from_parts(max_parallel: u32, max_depth: u8) -> Limits {
        Limits {
            max_parallel: max_parallel.max(1),
            max_depth,
        }
    }

    pub fn from_config(cfg: &Config) -> Limits {
        Self::from_parts(cfg.subagent_max_parallel, cfg.subagent_max_depth)
    }

    /// Whether a caller at depth may spawn at all: subagents on and
    /// depth < max_depth (root is depth 0).
    pub fn can_spawn(self, mode: Subagents, depth: u8) -> bool {
        mode != Subagents::Off && depth < self.max_depth
    }

    /// Validate one spawn. caller_may_spawn is true for the root and
    /// for children whose profile sets spawn: true.
    pub fn check_spawn(
        self,
        mode: Subagents,
        depth: u8,
        caller_may_spawn: bool,
    ) -> Result<(), SubagentError> {
        if mode == Subagents::Off {
            return Err(SubagentError::Disabled);
        }
        if depth >= self.max_depth {
            return Err(SubagentError::DepthReached);
        }
        if !caller_may_spawn {
            return Err(SubagentError::NotAllowedToSpawn);
        }
        Ok(())
    }
}
