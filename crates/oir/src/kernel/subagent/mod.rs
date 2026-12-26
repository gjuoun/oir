//! Sub-agent worker type, limits, spawn preparation and report delivery
//! (owner: OIR-23 / M2-T5, OIR-74): one built-in `worker` type, the
//! depth/parallel limits, the agent tool schema, and the agent_spawn /
//! agent_report event payload shapes. Spawn execution lives in the turn
//! loop, which owns the mutable Store and the model stream.

/// Tool name the model calls to start a child session.
pub const TOOL_NAME: &str = "agent";
/// Event kind recorded on the parent when a child is spawned.
pub const KIND_SPAWN: &str = "agent_spawn";
/// Event kind carrying a background child's report back to the parent.
pub const KIND_REPORT: &str = "agent_report";
/// Event kind for background-child status lines (queued/running).
pub const KIND_STATUS: &str = "agent_status";

mod error;
mod limits;
mod payload;
mod profile;
mod report_file;
mod request;
mod spawn;
#[cfg(test)]
mod tests;

pub use error::SubagentError;
pub use limits::Limits;
pub use payload::{last_report, report_payload, spawn_payload, tool_description, tool_schema};
pub use profile::{Context, DEFAULT_CONTEXT, MAX_STEPS, NAME};
pub use report_file::write_report;
pub use request::{SpawnRequest, parse_spawn_request, schema_instructions};
pub use spawn::{SpawnPlan, git_runner, make_worktree, prepare_spawn, prepare_spawn_detached};
