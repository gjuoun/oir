//! Rust SDK core for the oir loopback observation API.
//!
//! Pure data crate: wire types matching the daemon HTTP JSON exactly
//! (`types`), serde_json codec helpers (`codec`), the incremental SSE frame
//! parser with the same semantics as the panel `SseParser` (`sse`),
//! resume-cursor arithmetic and the `/api/stream` request builder (`cursor`).
//! No process, socket, filesystem or network APIs are used; the only
//! dependencies are `serde` and `serde_json`.
//!
//! On `wasm32-unknown-unknown` the crate builds as a `cdylib` exposing plain
//! C-ABI functions (`ffi`) that a TS/bun/browser host loads with
//! `WebAssembly.instantiate` (no WASI host, no bindgen glue).

pub mod codec;
pub mod cursor;
pub mod ffi;
pub mod sse;
pub mod types;

pub use codec::{
    SdkError, parse, parse_agui_event, parse_frames_json, parse_health, parse_session_event,
    parse_session_events, parse_session_jobs, parse_session_summary, parse_sessions,
    parse_stream_event, parse_version, payload_value, to_json_string, to_json_value,
};
pub use cursor::{
    BARE_SINCE_SEQ_MESSAGE, CursorState, StreamRequest, StreamResume, build_stream_request,
    id_greater,
};
pub use sse::{SseParser, parse_sse_frames, stream_event};
pub use types::{
    AgUiEvent, HealthResponse, JobInfo, JobTreeNode, SessionEvent, SessionEventsResponse,
    SessionJobsResponse, SessionSummary, SessionsResponse, SseFrame, StreamEvent, VersionResponse,
};
