//! Peer colleagues: templates, ACP stdio client, and background peer jobs.

mod acp;
mod acp_error;
mod acp_live;
mod acp_prompt;
mod acp_reader;
mod acp_session;
mod job;
mod job_guard;
mod job_ops;
mod job_report;
mod job_run;
mod job_start;
mod job_tool;
mod job_watchdog;
mod payload;
mod session;
mod session_prompt;
mod session_report;
mod template;
mod template_load;
mod template_parse;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/peer/tests.rs"]
mod tests;
#[cfg(test)]
pub(crate) use tests::job_gate;
mod transcript;

/// Tool name to start or continue a peer job.
pub const PROMPT_NAME: &str = "peer_prompt";
/// Tool name to steer a running peer job.
pub const STEER_NAME: &str = "peer_steer";
/// Tool name to cancel a running peer job turn.
pub const KILL_NAME: &str = "peer_kill";
/// All three flat peer tool names.
pub const TOOL_NAMES: [&str; 3] = [PROMPT_NAME, STEER_NAME, KILL_NAME];

/// True for any of the three peer tool names.
#[must_use]
pub fn is_peer_tool(name: &str) -> bool {
    TOOL_NAMES.contains(&name)
}

#[cfg(test)]
pub(crate) use job::job_test_gate;
pub(crate) use job::{discard_completed_if_live, discard_for_parent};
pub(crate) use job_ops::kill_by_id;

pub use acp::AcpConn;
pub use job::running_count;
pub use job::{CompletedPeer, KIND_MESSAGE, KIND_REPORT, KIND_SPAWN, KIND_TOOL, KIND_TURN};
pub use job_ops::{PeerCtx, kill_all_children};
pub(crate) use job_report::peer_job_status;
pub use job_report::{
    PeerWait, has_completed_for, has_running_for, inject_completed_peer, peer_wait_state,
};
pub use job_tool::call as call_tool;
pub use payload::{
    kill_description, kill_schema, prompt_description, prompt_schema, steer_description,
    steer_schema,
};
pub use session::{PeerSession, PeerTurnOutcome};
pub use template::{PeerKind, PeerLoad, PeerLoadError, PeerTemplate, parse_peer_template};
pub use template_load::{load_peer_templates, lookup_peer};
pub use transcript::transcript_path_for;
