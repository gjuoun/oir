//! Shared kernel vocabulary (owner: orchestrator; every module may use it).
//!
//! Event `kind` strings written to the store (turn loop, subagent and peer jobs).

/// Event kinds written to the store.
pub mod kind {
    pub const USER: &str = "user";
    pub const ASSISTANT: &str = "assistant";
    pub const TOOL_RESULT: &str = "tool_result";
    pub const COMPACTION: &str = "compaction";
    pub const CONTEXT: &str = "context";
    pub const STEER: &str = "steer";
    pub const TITLE: &str = "title";
    /// One model request that retried before succeeding.
    pub const RETRY: &str = "retry";
    /// Subagent job events.
    pub const AGENT_SPAWN: &str = "agent_spawn";
    pub const AGENT_REPORT: &str = "agent_report";
    pub const AGENT_STATUS: &str = "agent_status";
    /// Peer job events.
    pub const PEER_SPAWN: &str = "peer_spawn";
    pub const PEER_TURN: &str = "peer_turn";
    pub const PEER_REPORT: &str = "peer_report";
    /// Host-mode session events: the harness ACP session id recorded on
    /// start (resumed via session/load on later runs).
    pub const HOST_SESSION: &str = "host_session";
}
