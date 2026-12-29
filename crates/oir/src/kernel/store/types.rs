/// One immutable event row. Empty strings stand for NULL columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub id: String,
    pub parent_id: String,
    pub session_id: String,
    pub ts_ns: i64,
    pub kind: String,
    pub plugin_id: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tainted: bool,
    /// JSON document.
    pub payload: String,
}

/// A session row plus its event count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: String,
    pub created_ns: i64,
    /// Last event timestamp (created_ns when the session has no events).
    pub updated_ns: i64,
    pub head: String,
    pub cwd: String,
    pub title: String,
    pub n_events: i64,
    /// Set for a sub-agent's session: the session that spawned it.
    pub parent_session: String,
    /// The parent's `agent_spawn` event.
    pub spawn_event: String,
    /// Agent profile name.
    pub agent: String,
    /// User-chosen job name (empty = unnamed).
    pub name: String,
    /// Model recorded for detached runs (empty = none recorded).
    pub model: String,
    /// Effort recorded for detached runs (empty = none recorded).
    pub effort: String,
}

/// Options for [`Store::create_session`].
#[derive(Debug, Clone, Default)]
pub struct SessionOptions {
    /// Keeps an imported session's identity.
    pub id: Option<String>,
    pub parent_session: String,
    pub spawn_event: String,
    pub agent: String,
    /// Initial head: a forked sub-agent's session starts on an event of
    /// its parent's tree.
    pub head: String,
    pub title: String,
    /// User-chosen job name (empty = unnamed).
    pub name: String,
    /// Model to record on the row (empty = none).
    pub model: String,
    /// Effort to record on the row (empty = none).
    pub effort: String,
}

/// Options for [`Store::append`].
#[derive(Debug, Clone, Default)]
pub struct AppendOptions {
    pub plugin_id: String,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tainted: bool,
}
