//! Resume cursor arithmetic and the `/api/stream` request builder.
//!
//! Matches the panel `StreamConnection` / `buildStreamRequest` semantics
//! and the daemon cursor split in `apps/oir/src/client/daemon/http_stream.rs`:
//! a global id cursor (numeric max-monotonic advance, lexical fallback), a
//! per-session seq map, `Last-Event-ID` preferred over `since_id`, and a
//! bare `since_seq` without `session_id` rejected with the exact daemon
//! 400 message.

use std::collections::BTreeMap;

use crate::codec::SdkError;
use crate::types::StreamEvent;

/// Exact daemon 400 message for a bare `since_seq` without `session_id`.
pub const BARE_SINCE_SEQ_MESSAGE: &str = "since_seq is a per-session cursor: pass session_id with since_seq, or resume the global stream with Last-Event-ID / since_id";

/// Resume parameters for `GET /api/stream` (panel `StreamResume`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StreamResume {
    /// Global cursor (`since_id=` query parameter).
    pub since_id: Option<String>,
    /// Same cursor, preferred spelling (`Last-Event-ID` header).
    pub last_event_id: Option<String>,
    /// Per-session mode: requires `since_seq` to be meaningful, never bare.
    pub session_id: Option<String>,
    /// Per-session seq cursor (only valid with `session_id`).
    pub since_seq: Option<i64>,
}

impl StreamResume {
    /// Global resume from a `since_id` cursor.
    #[must_use]
    pub fn global(since_id: impl Into<String>) -> Self {
        StreamResume {
            since_id: Some(since_id.into()),
            ..StreamResume::default()
        }
    }

    /// Per-session resume from `(session_id, since_seq)`.
    #[must_use]
    pub fn session(session_id: impl Into<String>, since_seq: i64) -> Self {
        StreamResume {
            session_id: Some(session_id.into()),
            since_seq: Some(since_seq),
            ..StreamResume::default()
        }
    }

    /// Sets the preferred `Last-Event-ID` cursor.
    #[must_use]
    pub fn with_last_event_id(mut self, id: impl Into<String>) -> Self {
        self.last_event_id = Some(id.into());
        self
    }

    /// Sets the global `since_id` cursor.
    #[must_use]
    pub fn with_since_id(mut self, id: impl Into<String>) -> Self {
        self.since_id = Some(id.into());
        self
    }
}

/// True when SSE id `a` is greater than `b`: numeric when both parse as
/// finite decimal numbers (non-empty after trim), else lexical (panel
/// `idGreater`).
///
/// Documented narrowing vs the panel `Number(a)`: JS `Number` also accepts
/// `0x`/`0b`/`0o` literals, so such an id compares numerically in the panel
/// and lexically here. The daemon only emits decimal integer SSE ids, and
/// the packages/sdk TS fallback uses the same decimal rule, so wire behavior
/// and wasm-vs-TS output stay identical.
#[must_use]
pub fn id_greater(a: &str, b: &str) -> bool {
    let at = a.trim();
    let bt = b.trim();
    if !at.is_empty()
        && !bt.is_empty()
        && let (Ok(an), Ok(bn)) = (at.parse::<f64>(), bt.parse::<f64>())
        && an.is_finite()
        && bn.is_finite()
    {
        return an > bn;
    }
    a > b
}

/// Built `GET /api/stream` request: query pairs (in wire order) and the
/// `Last-Event-ID` header value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StreamRequest {
    /// Query pairs in URL order: `session_id`, `since_seq`, `since_id`.
    pub query: Vec<(String, String)>,
    /// `Last-Event-ID` header value, when resuming a global cursor.
    pub last_event_id: Option<String>,
}

impl StreamRequest {
    /// Form-encoded query string (`k=v&...`), or `""` when empty.
    #[must_use]
    pub fn query_string(&self) -> String {
        let mut out = String::new();
        for (i, (key, value)) in self.query.iter().enumerate() {
            if i > 0 {
                out.push('&');
            }
            out.push_str(&encode_component(key));
            out.push('=');
            out.push_str(&encode_component(value));
        }
        out
    }

    /// Full stream URL for a base URL (trailing slashes stripped).
    #[must_use]
    pub fn url(&self, base_url: &str) -> String {
        let base = base_url.trim().trim_end_matches('/');
        let qs = self.query_string();
        if qs.is_empty() {
            format!("{base}/api/stream")
        } else {
            format!("{base}/api/stream?{qs}")
        }
    }

    /// `Last-Event-ID` header value, when resuming.
    #[must_use]
    pub fn header_value(&self) -> Option<&str> {
        self.last_event_id.as_deref()
    }
}

/// Builds the `/api/stream` request for a resume state. Rejects a bare
/// `since_seq` (no `session_id`) with the daemon's exact 400 message.
pub fn build_stream_request(resume: Option<&StreamResume>) -> Result<StreamRequest, SdkError> {
    let last_event_id = resume
        .and_then(|r| r.last_event_id.clone().or_else(|| r.since_id.clone()))
        .filter(|id| !id.is_empty());
    let session_id = resume
        .and_then(|r| r.session_id.clone())
        .filter(|sid| !sid.is_empty());
    let since_seq = resume.and_then(|r| r.since_seq);
    if since_seq.is_some() && session_id.is_none() {
        return Err(SdkError::BadRequest(BARE_SINCE_SEQ_MESSAGE.to_owned()));
    }
    let mut query = Vec::new();
    if let Some(sid) = session_id {
        query.push(("session_id".to_owned(), sid));
        if let Some(seq) = since_seq {
            query.push(("since_seq".to_owned(), seq.to_string()));
        }
    }
    if let Some(id) = &last_event_id {
        query.push(("since_id".to_owned(), id.clone()));
    }
    Ok(StreamRequest {
        query,
        last_event_id,
    })
}

fn encode_component(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => {
                out.push(char::from(byte));
            }
            b' ' => out.push('+'),
            other => {
                out.push('%');
                out.push_str(&format!("{other:02X}"));
            }
        }
    }
    out
}

/// Reconnect cursor state: global `lastEventId` plus per-session seq map,
/// advanced max-monotonically so out-of-order frames never regress it.
/// Per-session `seq` values are `i64` (the daemon always emits integer
/// seqs; `sse::stream_event` drops fractional/out-of-`i64` seqs, a
/// documented narrowing vs the panel's `Number`-typed `seq`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CursorState {
    last_event_id: Option<String>,
    last_seq_by_session: BTreeMap<String, i64>,
}

impl CursorState {
    /// Seeds cursor state from an optional resume request.
    #[must_use]
    pub fn new(resume: Option<&StreamResume>) -> Self {
        let mut state = CursorState::default();
        if let Some(r) = resume {
            if let Some(id) = r.last_event_id.clone().or_else(|| r.since_id.clone()) {
                state.last_event_id = Some(id);
            }
            if let (Some(sid), Some(seq)) = (r.session_id.as_ref(), r.since_seq)
                && !sid.is_empty()
            {
                state.last_seq_by_session.insert(sid.clone(), seq);
            }
        }
        state
    }

    /// Observes one dispatched stream event and advances cursors (max only).
    pub fn observe(&mut self, ev: &StreamEvent) {
        if let Some(id) = &ev.id {
            let advance = self
                .last_event_id
                .as_deref()
                .is_none_or(|cur| id_greater(id, cur));
            if advance {
                self.last_event_id = Some(id.clone());
            }
        }
        if let (Some(sid), Some(seq)) = (&ev.session_id, ev.seq)
            && !sid.is_empty()
        {
            let advance = self
                .last_seq_by_session
                .get(sid)
                .is_none_or(|prev| seq > *prev);
            if advance {
                self.last_seq_by_session.insert(sid.clone(), seq);
            }
        }
    }

    /// Current global id cursor.
    #[must_use]
    pub fn last_event_id(&self) -> Option<&str> {
        self.last_event_id.as_deref()
    }

    /// Current per-session seq cursor.
    #[must_use]
    pub fn seq_for(&self, session_id: &str) -> Option<i64> {
        self.last_seq_by_session.get(session_id).copied()
    }

    /// Current resume state for a reconnect: `lastEventId` from the global
    /// cursor, `since_seq` from the session map only in per-session mode
    /// (global mode never carries a bare `since_seq`).
    #[must_use]
    pub fn current_resume(&self, base: Option<&StreamResume>) -> StreamResume {
        let mut resume = base.cloned().unwrap_or_default();
        if let Some(id) = &self.last_event_id {
            resume.last_event_id = Some(id.clone());
        }
        let session_id = resume.session_id.clone().filter(|sid| !sid.is_empty());
        if let Some(sid) = session_id {
            if let Some(seq) = self.last_seq_by_session.get(&sid) {
                resume.since_seq = Some(*seq);
            }
            resume.session_id = Some(sid);
        } else {
            resume.session_id = None;
            resume.since_seq = None;
        }
        resume
    }
}

#[cfg(test)]
mod tests;
