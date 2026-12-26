//! Shared kernel vocabulary (owner: orchestrator; every module may use it).
//!
//! Event `kind` strings written by the turn loop.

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
}
