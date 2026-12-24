//! Sub-agent profiles, limits, spawn preparation and report delivery
//! (owner: OIR-23 / M2-T5). Mirrors oi src/subagent.zig at M2 scale:
//! built-in general/explore profiles, the depth/parallel limits,
//! the agent tool schema, and the agent_spawn / agent_report
//! event payload shapes. Spawn execution lives in the turn loop, which
//! owns the mutable Store and the model stream.

mod error;
mod limits;
mod payload;
mod profile;
mod request;
mod spawn;
#[cfg(test)]
mod tests;

pub use error::SubagentError;
pub use limits::Limits;
pub use payload::{last_report, report_payload, spawn_payload, tool_description, tool_schema};
pub use profile::{
    Context, KIND_REPORT, KIND_SPAWN, KIND_STATUS, Profile, TOOL_NAME, builtin_profiles,
    find_profile, profile_names,
};
pub use request::{SpawnRequest, parse_spawn_request, profile_instructions};
pub use spawn::{SpawnPlan, git_runner, make_worktree, prepare_spawn};
