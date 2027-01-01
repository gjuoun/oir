//! JSON-RPC error-frame rendering for ACP responses (split from
//! acp_reader.rs for the 300-line gate): surface kiro's `error.data`
//! details with bounded messages and detail serialization.

use crate::kernel::wire::json::sval_opt;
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

/// Drop C0/DEL/C1 control characters (newlines and tabs survive), skip
/// leading whitespace and keep at most [MAX_ERROR_CHARS] chars in one
/// pass, so cleaning runs before any trim/empty check, leading blanks
/// cannot crowd out the real message, and the whole input is never
/// allocated.
fn clean_bounded(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .skip_while(|c| c.is_whitespace())
        .take(MAX_ERROR_CHARS)
        .collect()
}

fn non_empty(v: &Value) -> bool {
    match v {
        Value::String(s) => s.chars().any(|c| !c.is_control() && !c.is_whitespace()),
        Value::Null => false,
        _ => true,
    }
}

fn bounded_text(v: &Value) -> String {
    if let Some(s) = v.as_str() {
        return clean_bounded(s);
    }
    let mut sink = BoundedBuf {
        buf: Vec::new(),
        limit: MAX_ERROR_CHARS * 4,
    };
    let _ = serde_json::to_writer(&mut sink, v);
    clean_bounded(&String::from_utf8_lossy(&sink.buf))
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
    let __c1 = sval_opt(err, "message").map(clean_bounded);
    let __c2 = __c1.map(|m| m.trim().to_owned()).filter(|m| !m.is_empty());
    let msg = __c2.unwrap_or_else(|| "peer request failed".to_owned());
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
    let text = bounded_text(detail);
    let text = text.trim();
    if text.is_empty() {
        msg
    } else {
        format!("{msg}: {text}")
    }
}
