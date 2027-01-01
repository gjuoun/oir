// Shared helpers for the wire adapters: JSON field access on
// `serde_json::Value`, stream-result assembly, and provider errors.

use serde_json::Value;

use crate::kernel::llm::StreamDelta;
use crate::kernel::wire::WireError;

/// `s` cut to at most `max` bytes on a char boundary.
pub fn clip_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while end > 0 && !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// `value[key]` as a str, or "" when absent/not a string.
pub(crate) fn sval<'a>(value: &'a Value, key: &str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or("")
}

/// `value[key]` as an owned string, or "" when absent/not a string.
pub(crate) fn sown(value: &Value, key: &str) -> String {
    sval(value, key).to_owned()
}

/// `value[key]` as an optional str.
pub(crate) fn sval_opt<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// `value[key]` as a u64, or 0 when absent/not a number.
pub(crate) fn nval(value: &Value, key: &str) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(0)
}

/// `value[key]` as an i64, or 0 when absent/not a number.
pub(crate) fn ival(value: &Value, key: &str) -> i64 {
    value.get(key).and_then(Value::as_i64).unwrap_or(0)
}

/// `value[key]` as a bool, or false when absent/not a bool.
pub(crate) fn bval(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

/// Parse one SSE data payload; None when it is not JSON.
pub(crate) fn parse_sse(data: &str) -> Option<Value> {
    serde_json::from_str(data).ok()
}

/// A provider stream error; retryable errors carry status 503.
pub(crate) fn provider_error(message: String, retryable: bool) -> WireError {
    let mut wire = WireError::provider(message, retryable);
    if retryable {
        wire.status = Some(503);
    }
    wire
}

/// One tool-call stream delta.
pub(crate) fn tool_delta(index: u64, id: String, name: String, args_delta: String) -> StreamDelta {
    StreamDelta::ToolCall {
        index,
        id,
        name,
        args_delta,
    }
}

/// Serialize a request body, naming serialization failures uniformly.
pub(crate) fn serialize(body: &Value) -> Result<Vec<u8>, WireError> {
    serde_json::to_vec(body).map_err(|e| WireError::new(format!("serialize request: {e}"), false))
}

/// Text of a tool_result/image block content: the string itself, the
/// concatenation of array parts' `text`, or "" for any other shape.
pub(crate) fn joined_text(block: &Value) -> String {
    match block.get("content") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(parts)) => parts.iter().filter_map(|p| sval_opt(p, "text")).collect(),
        _ => String::new(),
    }
}
