use serde::Serialize as _;

fn serialize_payload<S: serde::Serializer>(raw: &str, serializer: S) -> Result<S::Ok, S::Error> {
    let value: serde_json::Value =
        serde_json::from_str(raw).unwrap_or_else(|_| serde_json::Value::String(raw.to_owned()));
    value.serialize(serializer)
}

/// One immutable event row. Ids are leased integers (see leases.rs).
/// Serializes with `payload` as parsed JSON (raw string when not JSON),
/// matching the HTTP API's event shape.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Event {
    pub id: i64,
    pub parent_id: Option<i64>,
    pub session_id: String,
    pub seq: i64,
    pub depth: i64,
    pub ts_ns: i64,
    pub kind: String,
    pub job_status: Option<String>,
    pub job_ref: Option<i64>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micro: i64,
    pub tainted: bool,
    /// JSON document.
    #[serde(serialize_with = "serialize_payload")]
    pub payload: String,
}

/// A session row plus its denormalized aggregates (pending overlay applied).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionInfo {
    pub id: String,
    pub created_ns: i64,
    /// Last event timestamp (created_ns when the session has no events).
    pub updated_ns: i64,
    pub head: Option<i64>,
    pub head_seq: i64,
    pub cwd: String,
    pub title: String,
    pub n_events: i64,
    pub tokens_in_total: i64,
    pub tokens_out_total: i64,
    pub cost_micro_total: i64,
    /// Set for a sub-agent's session: the session that spawned it.
    pub parent_session: String,
    /// The parent's `agent_spawn` event.
    pub spawn_event: Option<i64>,
    /// Agent profile name.
    pub agent: String,
    /// User-chosen job name (empty = unnamed).
    pub name: String,
    /// Model recorded for detached runs (empty = none recorded).
    pub model: String,
    /// Effort recorded for detached runs (empty = none recorded).
    pub effort: String,
    /// Root session of this session's tree (self for roots).
    pub root_session: String,
    /// Config profile the session was created under (OIR-191);
    /// `default` when never recorded. Child sessions inherit it.
    pub profile: String,
}

/// One row of the jobs projection: a spawn/job event plus the latest
/// status reported for it, maintained by the flusher (see jobs.rs).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct JobInfo {
    pub spawn_event_id: i64,
    pub session_id: Option<String>,
    pub parent_session: String,
    pub root_session: String,
    pub kind: String,
    pub agent: String,
    pub name: String,
    pub status: String,
    pub created_ns: i64,
    pub updated_ns: i64,
    pub ended_ns: Option<i64>,
    pub n_events: i64,
}

/// Options for [`Store::create_session`].
#[derive(Debug, Clone, Default)]
pub struct SessionOptions {
    /// Keeps an imported session's identity.
    pub id: Option<String>,
    pub parent_session: String,
    pub spawn_event: Option<i64>,
    pub agent: String,
    /// Initial head: a forked sub-agent's session starts on an event of
    /// its parent's tree.
    pub head: Option<i64>,
    pub title: String,
    /// User-chosen job name (empty = unnamed).
    pub name: String,
    /// Model to record on the row (empty = none).
    pub model: String,
    /// Effort to record on the row (empty = none).
    pub effort: String,
    /// Config profile to record on a root session's row (empty =
    /// `default`); a child session inherits its parent's profile.
    pub profile: String,
}

/// Snapshot of a session's append tip for incremental stats deltas (see
/// [`Store::head_mark`] / [`Store::events_since_mark`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeadMark {
    pub(super) seq: i64,
    pub(super) epoch: u64,
    pub(super) tip: bool,
}

impl HeadMark {
    /// True when the mark was taken at the session's append tip.
    #[cfg(test)]
    pub(crate) fn tip(&self) -> bool {
        self.tip
    }
}

/// Options for [`Store::append`].
#[derive(Debug, Clone, Default)]
pub struct AppendOptions {
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub tainted: bool,
    pub job_status: Option<String>,
    pub job_ref: Option<i64>,
    pub job_name: String,
    pub cost_micro: i64,
}
