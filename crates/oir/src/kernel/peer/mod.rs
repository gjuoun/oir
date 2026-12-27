//! Peer colleagues: templates, ACP stdio client, `oir` peer sessions in
//! the same daemon, and background peer jobs.

mod acp;
mod acp_live;
mod acp_reader;
mod job;
mod job_ops;
mod job_report;
mod job_run;
mod job_session;
mod job_start;
mod oir;
mod payload;
mod session;
mod template;
mod template_parse;
#[cfg(test)]
mod tests;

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
pub(crate) use job_ops::job_test_gate;

pub use acp::AcpConn;
pub use job::{CompletedPeer, KIND_REPORT, KIND_SPAWN, KIND_TURN, call as call_tool};
pub use job_ops::{PeerCtx, kill_all_children, running_count};
pub use job_report::{
    completion_notified, has_completed_for, has_running_for, inject_completed_peer,
};
pub use oir::{OirHost, OirPeerSession, OirTurnFuture, OirTurnOutcome, OirTurnRequest};
pub use payload::{
    kill_description, kill_schema, prompt_description, prompt_schema, steer_description,
    steer_schema,
};
pub use session::{PeerSession, PeerTurnOutcome};
pub use template::{
    PeerKind, PeerLoad, PeerLoadError, PeerTemplate, load_peer_templates, lookup_peer,
    parse_peer_template,
};
