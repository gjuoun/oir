//! Shared kernel vocabulary (owner: orchestrator; every module may use it).
//!
//! Mirrors oi `src/gate.zig` (ToolClass / Decision / Verdict) and the event
//! `kind` strings written by `src/Turn.zig` / `src/agent.zig`.

/// What a tool does, for the capability gate (`src/gate.zig` ToolClass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ToolClass {
    /// Reads files; no side effects.
    Read,
    /// Mutates the workspace.
    Write,
    /// Arbitrary commands inside the OS sandbox.
    Shell,
    /// MCP servers: unknown side effects.
    Remote,
    /// In-process network access (web_fetch, web_search).
    Net,
    /// tool_search, codemode (inner calls are gated individually).
    Meta,
    /// Trusted local plugin code.
    Plugin,
}

/// Gate decision (`src/gate.zig` Decision).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny,
    Ask,
    Review,
}

/// Gate verdict (`src/gate.zig` Verdict).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Verdict {
    pub decision: Decision,
    pub reason: String,
    /// One-line description shown when asking.
    pub summary: String,
    /// Rules an "always allow" answer would save.
    pub suggest: Vec<String>,
}

/// Permission mode (oi src/config.zig PermissionMode).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionMode {
    /// Reads auto-approved; writes, shell and MCP ask.
    Ask,
    /// Reads and in-workspace edits run; risky calls are reviewed by a model.
    Auto,
    /// Every call is approved, unreviewed (hard limits and deny rules still apply).
    Yolo,
    /// Writes, shell and MCP are denied.
    ReadOnly,
}

impl PermissionMode {
    pub fn parse(s: &str) -> Option<PermissionMode> {
        match s {
            "ask" => Some(PermissionMode::Ask),
            "auto" => Some(PermissionMode::Auto),
            "yolo" => Some(PermissionMode::Yolo),
            "read-only" | "readonly" | "read_only" => Some(PermissionMode::ReadOnly),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PermissionMode::Ask => "ask",
            PermissionMode::Auto => "auto",
            PermissionMode::Yolo => "yolo",
            PermissionMode::ReadOnly => "read-only",
        }
    }
}

/// Event kinds written to the store (oi's `kind` strings).
pub mod kind {
    pub const USER: &str = "user";
    pub const ASSISTANT: &str = "assistant";
    pub const TOOL_RESULT: &str = "tool_result";
    pub const COMPACTION: &str = "compaction";
    pub const CONTEXT: &str = "context";
    pub const STEER: &str = "steer";
    pub const TITLE: &str = "title";
}
