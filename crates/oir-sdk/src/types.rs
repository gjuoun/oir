//! Wire types for the loopback daemon HTTP API.
//!
//! Field names and JSON shapes match `apps/oir/src/client/daemon/http_shapes.rs`,
//! `http.rs`, `http_stream.rs`, `http_meta.rs` and
//! `kernel/store/{history,types}.rs` exactly: snake_case store rows,
//! AG-UI-style camelCase fields on the stream event, and the panel
//! `SseFrame` / `StreamEvent` shapes.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Session summary row (`SessionSummary` in store/history.rs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: String,
    pub created_ns: i64,
    pub updated_ns: i64,
    pub head: Option<i64>,
    pub head_seq: i64,
    pub cwd: String,
    pub title: String,
    pub n_events: i64,
    pub parent_session: String,
    pub root_session: String,
    pub spawn_event: Option<i64>,
    pub agent: String,
    pub name: String,
    pub model: String,
    pub effort: String,
    pub tokens_in_total: i64,
    pub tokens_out_total: i64,
    pub cost_micro_total: i64,
}

/// One store event as REST JSON; `payload` is parsed JSON when the stored
/// payload was valid JSON, else the raw string.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionEvent {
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
    pub payload: Value,
}

/// `GET /api/sessions` response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionsResponse {
    pub sessions: Vec<SessionSummary>,
    pub count: usize,
}

/// `GET /api/sessions/{id}/events` response body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SessionEventsResponse {
    pub session_id: String,
    pub since_seq: i64,
    pub events: Vec<SessionEvent>,
    pub next_since_seq: i64,
    pub has_more: bool,
}

/// One jobs-projection row (`JobInfo` in store/types.rs).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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

/// Recursive job-tree node: `{job, session, children}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JobTreeNode {
    pub job: JobInfo,
    pub session: Option<SessionSummary>,
    pub children: Vec<JobTreeNode>,
}

/// `GET /api/sessions/{id}/jobs` response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionJobsResponse {
    pub root_session: String,
    pub root: Option<SessionSummary>,
    pub sessions: Vec<SessionSummary>,
    pub jobs: Vec<JobInfo>,
    pub tree: Vec<JobTreeNode>,
}

/// `GET /api/health` response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: String,
    pub version: String,
}

/// `GET /api/version` response body.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionResponse {
    pub version: String,
}

/// One raw SSE frame as parsed from the stream (`data` still a string).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SseFrame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    pub event: String,
    pub data: String,
}

/// One dispatched stream event: `data` JSON-parsed when possible, else the
/// raw string; `id` is the global SSE frame id and `globalId` its numeric form.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StreamEvent {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "globalId", default, skip_serializing_if = "Option::is_none")]
    pub global_id: Option<i64>,
    pub event: String,
    pub data: Value,
    pub raw: String,
    #[serde(rename = "sessionId", default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seq: Option<i64>,
}

/// AG-UI-style SSE event (`agui_event` in http_shapes.rs): common fields on
/// every event (`type`, global `id`, `event_id`, `session_id`/`threadId`,
/// per-session `seq`, `ts_ns`, store `kind`, parsed `payload`, token/cost/job
/// bookkeeping) plus the kind-specific AG-UI delta fields (`role`, `messageId`,
/// `contentDelta`, `toolCallId`, `toolCallName`, `delta`, `content`, `name`,
/// `value`, `runId`).
///
/// Wire fidelity: the daemon always emits `type` (so it is non-optional) and
/// never emits an `event` field (there is none here). `value` is only sent on
/// `CUSTOM` events and is then always present, possibly as JSON `null` when
/// the stored payload was `null`: presence is preserved as `None` = key
/// absent, `Some(Value::Null)` = explicit JSON `null`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgUiEvent {
    #[serde(rename = "type")]
    pub event_type: String,
    pub id: i64,
    pub event_id: i64,
    pub session_id: String,
    #[serde(rename = "threadId")]
    pub thread_id: String,
    pub seq: i64,
    pub ts_ns: i64,
    pub kind: String,
    pub parent_id: Option<i64>,
    pub depth: i64,
    pub job_status: Option<String>,
    pub job_ref: Option<i64>,
    pub tokens_in: i64,
    pub tokens_out: i64,
    pub cost_micro: i64,
    pub tainted: bool,
    pub payload: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    #[serde(rename = "messageId", default, skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    #[serde(
        rename = "contentDelta",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub content_delta: Option<String>,
    #[serde(
        rename = "toolCallId",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tool_call_id: Option<String>,
    #[serde(
        rename = "toolCallName",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub tool_call_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delta: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_present_value"
    )]
    pub value: Option<Value>,
    #[serde(rename = "runId", default, skip_serializing_if = "Option::is_none")]
    pub run_id: Option<String>,
}

/// Deserializes a present field as `Some(value)` so JSON `null` becomes
/// `Some(Value::Null)` instead of `None` (serde's plain `Option` collapses
/// null and absent). Absent keys still take `#[serde(default)]`.
fn deserialize_present_value<'de, D>(deserializer: D) -> Result<Option<Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    Value::deserialize(deserializer).map(Some)
}

#[cfg(test)]
mod tests;
