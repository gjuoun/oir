//! Incremental SSE parser matching `apps/panel/src/lib/sse.ts` semantics:
//! arbitrary chunk boundaries, CRLF normalization with a held trailing CR,
//! comment/heartbeat lines dropped, multi-line data joined with `\n`,
//! `id`/`event` fields, frames emitted on the blank line, and no flush of an
//! unterminated tail at EOF (`push` never emits it).

use serde_json::Value;

use crate::codec::payload_value;
use crate::types::{SseFrame, StreamEvent};

/// Incremental SSE frame parser. Feed arbitrary chunks with
/// [`SseParser::push`]; frames are emitted on the blank line that terminates
/// them. An unterminated tail is never emitted by `push`; call
/// [`SseParser::flush`] only for whole-body parsing ([`parse_sse_frames`]).
#[derive(Debug, Clone, Default)]
pub struct SseParser {
    buffer: String,
}

impl SseParser {
    /// Creates an empty parser.
    #[must_use]
    pub fn new() -> Self {
        SseParser {
            buffer: String::new(),
        }
    }

    /// Feeds one chunk and returns the frames completed by it.
    pub fn push(&mut self, chunk: &str) -> Vec<SseFrame> {
        // Normalize CRLF over the joined buffer, holding a trailing CR
        // back: a chunk boundary between CR and LF must not turn one
        // CRLF into two LFs (which would split a multi-line data frame
        // at the blank line). The held CR rejoins the next chunk before
        // normalization.
        let mut text = String::with_capacity(self.buffer.len() + chunk.len());
        text.push_str(&self.buffer);
        text.push_str(chunk);
        let held_cr = if text.ends_with('\r') {
            text.pop();
            "\r"
        } else {
            ""
        };
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        self.buffer = normalized;
        self.buffer.push_str(held_cr);
        let mut frames = Vec::new();
        while let Some(idx) = self.buffer.find("\n\n") {
            let block = self.buffer[..idx].to_owned();
            self.buffer = self.buffer[idx + 2..].to_owned();
            if let Some(frame) = parse_block(&block) {
                frames.push(frame);
            }
        }
        frames
    }

    /// Whole-body helper: normalizes any held trailing CR and parses the
    /// unterminated tail. Never call this on a live stream at EOF.
    pub fn flush(&mut self) -> Vec<SseFrame> {
        let block = self.buffer.replace("\r\n", "\n").replace('\r', "\n");
        self.buffer.clear();
        parse_block(&block).into_iter().collect()
    }

    /// Bytes currently buffered (unterminated tail included).
    #[must_use]
    pub fn buffered_len(&self) -> usize {
        self.buffer.len()
    }
}

fn parse_block(block: &str) -> Option<SseFrame> {
    let mut id: Option<String> = None;
    let mut event = "message".to_owned();
    let mut data_lines: Vec<&str> = Vec::new();
    for line in block.split('\n') {
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        let colon = line.find(':');
        let field = colon.map_or(line, |c| &line[..c]);
        let mut value = colon.map_or("", |c| &line[c + 1..]);
        if let Some(stripped) = value.strip_prefix(' ') {
            value = stripped;
        }
        match field {
            "data" => data_lines.push(value),
            "event" => event = value.to_owned(),
            "id" if !value.contains('\0') => id = Some(value.to_owned()),
            _ => {}
        }
    }
    if data_lines.is_empty() {
        return None;
    }
    Some(SseFrame {
        id,
        event,
        data: data_lines.join("\n"),
    })
}

/// Parses a whole SSE body at once (`push` + `flush`, the panel
/// `parseSseFrames` helper). Live streams must not flush at EOF.
#[must_use]
pub fn parse_sse_frames(text: &str) -> Vec<SseFrame> {
    let mut parser = SseParser::new();
    let mut frames = parser.push(text);
    frames.extend(parser.flush());
    frames
}

/// Converts one raw SSE frame into a dispatched stream event
/// (panel `toStreamEvent`): `data` JSON-parsed when possible, else the raw
/// string; `globalId` set when the frame id parses as a finite integer
/// fitting `i64` (empty id -> `0`); `sessionId`/`seq` lifted from an object
/// `data` when `seq` is an integer fitting `i64`.
///
/// Documented narrowing vs the panel `Number` + `Number.isFinite` rule: the
/// panel accepts hex/binary/octal ids (`0x10`), fractional or out-of-`i64`
/// `globalId`s and non-integer `seq`, while the wire types here are `i64`
/// and match packages/sdk `parseGlobalId`/`Number.isInteger` exactly, so
/// wasm and TS outputs are identical. The daemon only emits decimal `i64`
/// ids and integer seqs.
#[must_use]
pub fn stream_event(frame: &SseFrame) -> StreamEvent {
    let data = payload_value(&frame.data);
    let mut out = StreamEvent {
        id: frame.id.clone(),
        global_id: frame.id.as_deref().and_then(parse_global_id),
        event: frame.event.clone(),
        data,
        raw: frame.data.clone(),
        session_id: None,
        seq: None,
    };
    if let Value::Object(map) = &out.data {
        if let Some(Value::String(sid)) = map.get("session_id") {
            out.session_id = Some(sid.clone());
        }
        if let Some(Value::Number(n)) = map.get("seq") {
            out.seq = n.as_i64();
        }
    }
    out
}

/// Parses an SSE id into the numeric `globalId`: empty -> `0`, decimal
/// integer (optionally signed/exponent) fitting `i64` -> value, anything
/// else (hex/binary/octal, fractional, out of `i64` range, non-numeric) ->
/// `None` (see the narrowing note on [`stream_event`]).
fn parse_global_id(id: &str) -> Option<i64> {
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return Some(0);
    }
    if let Ok(n) = trimmed.parse::<i64>() {
        return Some(n);
    }
    let n = trimmed.parse::<f64>().ok()?;
    if n.is_finite()
        && n.fract() == 0.0
        && (-9_223_372_036_854_775_808.0..9_223_372_036_854_775_808.0).contains(&n)
    {
        #[allow(clippy::cast_possible_truncation)]
        Some(n as i64)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
