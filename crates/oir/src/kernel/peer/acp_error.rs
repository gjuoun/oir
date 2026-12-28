//! JSON-RPC error-frame rendering for ACP responses (split from
//! acp_reader.rs for the 300-line gate): surface kiro's `error.data`
//! details with bounded messages and detail serialization.

use serde_json::Value;

const MAX_ERROR_CHARS: usize = 1000;

/// `io::Write` sink that keeps at most `limit` bytes but reports every
/// write as consumed, so `serde_json::to_writer` never buffers a huge
/// value in full just to truncate it afterwards.
struct BoundedBuf {
    buf: Vec<u8>,
    limit: usize,
}

impl std::io::Write for BoundedBuf {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        let room = self.limit.saturating_sub(self.buf.len());
        let take = room.min(data.len());
        self.buf.extend_from_slice(&data[..take]);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn non_empty(v: &Value) -> bool {
    match v {
        Value::String(s) => !s.trim().is_empty(),
        Value::Null => false,
        _ => true,
    }
}

fn bounded_text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return s.trim().chars().take(MAX_ERROR_CHARS).collect();
    }
    let mut sink = BoundedBuf {
        buf: Vec::new(),
        limit: MAX_ERROR_CHARS * 4,
    };
    let _ = serde_json::to_writer(&mut sink, v);
    String::from_utf8_lossy(&sink.buf)
        .chars()
        .take(MAX_ERROR_CHARS)
        .collect()
}

fn data_has_other(d: &Value) -> bool {
    match d {
        Value::Object(map) => map.iter().any(|(k, v)| k != "details" && non_empty(v)),
        Value::Null => false,
        _ => non_empty(d),
    }
}

/// Render a JSON-RPC error frame for the awaiting request. Some
/// harnesses (kiro) put the real cause in error.data.details behind a
/// generic message ("Internal error"); keep it (bounded) instead of
/// dropping it. Blank details are skipped; message and detail are
/// bounded to [MAX_ERROR_CHARS] characters.
pub(super) fn response_error(err: &Value) -> String {
    let msg = err
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("peer request failed");
    let msg: String = super::transcript::clean_controls(msg)
        .chars()
        .take(MAX_ERROR_CHARS)
        .collect();
    let data = err.get("data").filter(|v| !v.is_null());
    let detail = match data {
        None => None,
        Some(d) => match d.get("details").filter(|v| !v.is_null()) {
            Some(details) if non_empty(details) => Some(details),
            Some(_) if data_has_other(d) => Some(d),
            Some(_) => None,
            None => Some(d),
        },
    };
    let Some(detail) = detail else {
        return msg;
    };
    let text = super::transcript::clean_controls(bounded_text(detail).trim());
    if text.is_empty() {
        msg
    } else {
        format!("{msg}: {text}")
    }
}
