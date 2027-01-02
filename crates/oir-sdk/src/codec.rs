//! JSON codec helpers over serde_json: typed parse/serialize for the
//! daemon wire shapes, plus the payload value-or-raw-string rule used by
//! the daemon (`payload_value` in http_shapes.rs).

use std::fmt;

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::types::{
    AgUiEvent, HealthResponse, SessionEvent, SessionEventsResponse, SessionJobsResponse,
    SessionSummary, SessionsResponse, SseFrame, StreamEvent, VersionResponse,
};

/// Error returned by the codec, cursor and request-builder helpers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SdkError {
    /// JSON (de)serialization failure.
    Json(String),
    /// Client-side request validation failure (mirrors a daemon 400).
    BadRequest(String),
}

impl SdkError {
    /// HTTP status the daemon would answer with for this error, when the
    /// failure corresponds to a daemon response (400 for `BadRequest`).
    #[must_use]
    pub fn status(&self) -> Option<u16> {
        match self {
            SdkError::BadRequest(_) => Some(400),
            SdkError::Json(_) => None,
        }
    }

    /// Human-readable error message.
    #[must_use]
    pub fn message(&self) -> &str {
        match self {
            SdkError::Json(m) | SdkError::BadRequest(m) => m,
        }
    }
}

impl fmt::Display for SdkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for SdkError {}

/// Parses an event payload when it is JSON, else keeps the raw string
/// (daemon `payload_value` semantics).
#[must_use]
pub fn payload_value(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_owned()))
}

/// Deserializes any wire type from JSON text.
pub fn parse<T: DeserializeOwned>(json: &str) -> Result<T, SdkError> {
    serde_json::from_str(json).map_err(|e| SdkError::Json(e.to_string()))
}

/// Serializes any wire type to compact JSON text.
pub fn to_json_string<T: Serialize + ?Sized>(value: &T) -> Result<String, SdkError> {
    serde_json::to_string(value).map_err(|e| SdkError::Json(e.to_string()))
}

/// Serializes any wire type to a `serde_json::Value`.
pub fn to_json_value<T: Serialize + ?Sized>(value: &T) -> Result<Value, SdkError> {
    serde_json::to_value(value).map_err(|e| SdkError::Json(e.to_string()))
}

/// Parses a `GET /api/sessions` response body.
pub fn parse_sessions(json: &str) -> Result<SessionsResponse, SdkError> {
    parse(json)
}

/// Parses one session summary body.
pub fn parse_session_summary(json: &str) -> Result<SessionSummary, SdkError> {
    parse(json)
}

/// Parses a `GET /api/sessions/{id}/events` response body.
pub fn parse_session_events(json: &str) -> Result<SessionEventsResponse, SdkError> {
    parse(json)
}

/// Parses one REST event row.
pub fn parse_session_event(json: &str) -> Result<SessionEvent, SdkError> {
    parse(json)
}

/// Parses a `GET /api/sessions/{id}/jobs` response body.
pub fn parse_session_jobs(json: &str) -> Result<SessionJobsResponse, SdkError> {
    parse(json)
}

/// Parses a `GET /api/health` response body.
pub fn parse_health(json: &str) -> Result<HealthResponse, SdkError> {
    parse(json)
}

/// Parses a `GET /api/version` response body.
pub fn parse_version(json: &str) -> Result<VersionResponse, SdkError> {
    parse(json)
}

/// Parses one AG-UI-style SSE event payload.
pub fn parse_agui_event(json: &str) -> Result<AgUiEvent, SdkError> {
    parse(json)
}

/// Parses a JSON array of raw SSE frames (JSON input; the SSE-text parser
/// is `sse::parse_sse_frames`).
pub fn parse_frames_json(json: &str) -> Result<Vec<SseFrame>, SdkError> {
    parse(json)
}

/// Parses one dispatched stream event.
pub fn parse_stream_event(json: &str) -> Result<StreamEvent, SdkError> {
    parse(json)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn payload_value_parses_json_else_raw_string() {
        assert_eq!(payload_value("{\"a\":1}"), json!({"a": 1}));
        assert_eq!(payload_value("[1,2]"), json!([1, 2]));
        assert_eq!(payload_value("\"quoted\""), json!("quoted"));
        assert_eq!(payload_value("plain text"), json!("plain text"));
        assert_eq!(payload_value(""), json!(""));
    }

    #[test]
    fn typed_parse_helpers_decode_daemon_bodies() -> Result<(), String> {
        let sessions = parse_sessions(r#"{"sessions":[],"count":0}"#).map_err(|e| e.to_string())?;
        assert_eq!(sessions.count, 0);
        let health =
            parse_health(r#"{"status":"ok","version":"0.0.16"}"#).map_err(|e| e.to_string())?;
        assert_eq!(health.status, "ok");
        let version = parse_version(r#"{"version":"0.0.16"}"#).map_err(|e| e.to_string())?;
        assert_eq!(version.version, "0.0.16");
        let events = parse_session_events(
            r#"{"session_id":"s1","since_seq":0,"events":[],"next_since_seq":0,"has_more":false}"#,
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(events.session_id, "s1");
        let jobs = parse_session_jobs(
            r#"{"root_session":"s1","root":null,"sessions":[],"jobs":[],"tree":[]}"#,
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(jobs.root_session, "s1");
        Ok(())
    }

    #[test]
    fn invalid_json_is_a_json_error() {
        let err = parse::<SessionSummary>("{}");
        assert!(matches!(err, Err(SdkError::Json(_))));
        let err = parse_frames_json("not json");
        assert!(matches!(err, Err(SdkError::Json(_))));
    }

    #[test]
    fn serialize_helpers_emit_compact_json() -> Result<(), String> {
        let value = json!({"version": "0.0.16"});
        let resp = parse_version(&value.to_string()).map_err(|e| e.to_string())?;
        assert_eq!(
            to_json_string(&resp).map_err(|e| e.to_string())?,
            value.to_string()
        );
        assert_eq!(to_json_value(&resp).map_err(|e| e.to_string())?, value);
        Ok(())
    }

    #[test]
    fn error_status_and_display() {
        let bad = SdkError::BadRequest("msg".to_owned());
        assert_eq!(bad.status(), Some(400));
        assert_eq!(bad.message(), "msg");
        assert_eq!(bad.to_string(), "msg");
        let json_err = SdkError::Json("bad".to_owned());
        assert_eq!(json_err.status(), None);
    }

    #[test]
    fn stream_event_parse_helper_keeps_optional_fields() -> Result<(), String> {
        let ev = parse_stream_event(
            r#"{"id":"7","globalId":7,"event":"message","data":"raw","raw":"raw"}"#,
        )
        .map_err(|e| e.to_string())?;
        assert_eq!(ev.id.as_deref(), Some("7"));
        assert_eq!(ev.global_id, Some(7));
        assert_eq!(ev.data, json!("raw"));
        assert_eq!(ev.session_id, None);
        assert_eq!(ev.seq, None);
        Ok(())
    }
}
