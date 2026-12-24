use crate::kernel::types::PermissionMode;

/// Tool name the model calls to start a child session.
pub const TOOL_NAME: &str = "agent";

/// Event kind recorded on the parent when a child is spawned.
pub const KIND_SPAWN: &str = "agent_spawn";
/// Event kind carrying a background child's report back to the parent.
pub const KIND_REPORT: &str = "agent_report";
/// Event kind for background-child status lines (queued/running).
pub const KIND_STATUS: &str = "agent_status";

/// How much conversation a child starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Context {
    /// Only the task.
    #[default]
    Fresh,
    /// The parent's whole history up to the spawning assistant turn.
    Fork,
}

impl Context {
    pub fn parse(s: &str) -> Option<Context> {
        match s {
            "fresh" => Some(Context::Fresh),
            "fork" => Some(Context::Fork),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Context::Fresh => "fresh",
            Context::Fork => "fork",
        }
    }
}

/// One sub-agent profile (oi Profile). tools None inherits the
/// parent's tools; mode None inherits the parent's permission mode.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Profile {
    pub name: &'static str,
    pub description: &'static str,
    pub tools: Option<Vec<&'static str>>,
    pub mode: Option<PermissionMode>,
    /// Kept for parity; children inherit the parent's model in this card.
    pub model: &'static str,
    /// Kept for parity; children inherit the parent's stream options.
    pub effort: &'static str,
    pub max_steps: usize,
    /// May start sub-agents of its own (still bounded by max_depth).
    pub spawn: bool,
    pub context: Context,
    /// Run in a git worktree by default.
    pub worktree: bool,
    /// Run in the background by default.
    pub background: bool,
    pub network: bool,
    /// Appended to the child's system prompt.
    pub body: &'static str,
    /// Where it came from: "builtin" here (no custom discovery in M2).
    pub source: &'static str,
}

/// The built-in profiles, in stable order: general, explore.
pub fn builtin_profiles() -> Vec<Profile> {
    vec![
        Profile {
            name: "general",
            description: "your tools and permissions (research, a focused fix, a review)",
            tools: None,
            mode: None,
            model: "",
            effort: "",
            max_steps: 50,
            spawn: false,
            context: Context::Fresh,
            worktree: false,
            background: false,
            network: true,
            body: "",
            source: "builtin",
        },
        Profile {
            name: "explore",
            description: "read-only codebase search: where is X, how does Y work",
            tools: Some(vec!["read", "bash"]),
            mode: Some(PermissionMode::ReadOnly),
            model: "",
            effort: "low",
            max_steps: 40,
            spawn: false,
            context: Context::Fresh,
            worktree: false,
            background: false,
            network: true,
            body: "You search and read; you never modify files. Use grep and glob rather than reading whole directories, and read only the parts of files you need. Quote the exact lines your conclusions rest on, with paths and line numbers.",
            source: "builtin",
        },
    ]
}

/// Look up a built-in profile by name.
pub fn find_profile(name: &str) -> Option<Profile> {
    builtin_profiles().into_iter().find(|p| p.name == name)
}

/// Known profile names, in builtin order.
pub fn profile_names() -> Vec<&'static str> {
    builtin_profiles().into_iter().map(|p| p.name).collect()
}
