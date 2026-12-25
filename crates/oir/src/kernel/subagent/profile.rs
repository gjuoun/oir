/// The one built-in sub-agent type: inherits the parent's tools and
/// permissions, never spawns children, starts fresh, has no profile body.
pub const NAME: &str = "worker";
/// Default step budget for a worker child.
pub const MAX_STEPS: usize = 50;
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
