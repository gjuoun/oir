/// Default context for a sub-agent job started without an explicit
/// `context` (a template's own context wins when set).
pub const DEFAULT_CONTEXT: Context = Context::Fresh;

/// How much conversation a child starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, strum::EnumString, strum::IntoStaticStr)]
#[strum(serialize_all = "lowercase")]
pub enum Context {
    /// Only the task.
    #[default]
    Fresh,
    /// The parent's whole history up to the spawning assistant turn.
    Fork,
}
