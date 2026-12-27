/// Name of the built-in default sub-agent template: the `general`
/// template (see template.rs), which inherits the parent's tools and
/// permissions, never spawns children, and starts fresh by default.
pub const NAME: &str = "general";
/// Default context for a worker child.
pub const DEFAULT_CONTEXT: Context = Context::Fresh;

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
