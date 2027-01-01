//! Subagent-job preset templates, limits, spawn preparation and report delivery
//! (owner: OIR-23 / M2-T5, OIR-74, W-5): user-supplied markdown
//! templates (no built-in template), the depth/parallel limits, the agent
//! tool schemas (prompt / steer / kill), and the agent_spawn /
//! agent_report event payload shapes. Spawn execution lives in the turn
//! loop, which owns the mutable Store and the model stream.

/// Tool name the model calls to start or continue a subagent job session.
pub const PROMPT_NAME: &str = "agent_prompt";
/// Tool name the model calls to steer a running/queued subagent job.
pub const STEER_NAME: &str = "agent_steer";
/// Tool name the model calls to cancel a subagent job's current turn.
pub const KILL_NAME: &str = "agent_kill";
/// All three flat sub-agent tool names.
pub const TOOL_NAMES: [&str; 3] = [PROMPT_NAME, STEER_NAME, KILL_NAME];
/// Legacy single-tool name, accepted only as a parse/dispatch alias
/// (never advertised in any schema or tool list).
pub const LEGACY_TOOL_NAME: &str = "agent";

/// True for any of the three flat agent tool names.
pub fn is_agent_tool(name: &str) -> bool {
    TOOL_NAMES.contains(&name)
}

/// Action fixed by a tool name; `None` for the legacy `agent` name
/// (whose `action` field decides) and for unknown names.
pub fn action_for_tool(name: &str) -> Option<AgentAction> {
    match name {
        PROMPT_NAME => Some(AgentAction::Prompt),
        STEER_NAME => Some(AgentAction::Steer),
        KILL_NAME => Some(AgentAction::Kill),
        _ => None,
    }
}
/// Subagent event kinds, re-exported from the shared vocabulary.
pub use crate::kernel::types::kind::{
    AGENT_REPORT as KIND_REPORT, AGENT_SPAWN as KIND_SPAWN, AGENT_STATUS as KIND_STATUS,
};

mod error;
mod limits;
mod payload;
mod profile;
mod report_file;
mod request;
mod spawn;
mod spawn_template;
mod template;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/subagent/tests/mod.rs"]
mod tests;

pub use crate::kernel::catalog::{ModelResolver, ResolvedModel};
pub use error::SubagentError;
pub use limits::Limits;
pub use payload::{
    kill_description, kill_schema, last_report, prompt_description, prompt_schema, spawn_payload,
    steer_description, steer_schema,
};
pub use profile::{Context, DEFAULT_CONTEXT};
pub use report_file::write_report;
pub use request::{
    AgentAction, AgentRequest, SpawnRequest, input_starts_new_job, parse_agent_request,
    parse_agent_request_for, parse_spawn_request,
};
pub use spawn::{SpawnPlan, prepare_spawn};
pub use template::{
    Template, default_templates, load_templates, lookup_template, parse_template, template_names,
};
