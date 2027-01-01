//! Global SSE stream (`GET /api/stream`).
//!
//! Cursor semantics (kept deliberately separate):
//! - **Global mode (default)** resumes by *global* event id: the
//!   `Last-Event-ID` header (preferred) or `?since_id=` — replay is
//!   `events_after_id(cursor, ..)` and live hub events are deduplicated
//!   by `id > last_sent`. SSE frames carry `id: <global event id>`.
//! - **Per-session mode** (`?session_id=<id>&since_seq=<seq>`) resumes
//!   by *per-session* seq, exactly like
//!   `GET /api/sessions/{id}/events?since_seq=`: replay is
//!   `events_after_seq(session, since_seq, ..)` filtered to that
//!   session. A bare `since_seq` without `session_id` on the global
//!   stream is a client error (400) — seq alone names no global place.
//! - The hub subscription is created *before* replay is read, so events
//!   committed during replay arrive live as well and are deduplicated
//!   by global id. A lagged hub receiver refills from `events_after_id`.
//! - Heartbeat: comment frames (`: heartbeat`) at the configured
//!   interval keep idle streams alive.

use std::collections::VecDeque;

use tokio::io::AsyncWriteExt;
use tokio::net::TcpStream;

use crate::kernel::store::{Event, HubReceiver, HubRecvError, Store};
use crate::kernel::wire::json::sval_opt;

use super::http::{HttpState, err_response, query_int, send, store_err};
use super::http_shapes::agui_event;
use super::http_wire::{Request, Response, cors_headers, write_head};

const REPLAY_LIMIT: usize = 10_000;

struct StreamState {
    store: Store,
    live: HubReceiver,
    buffered: VecDeque<Event>,
    last_id: i64,
    session_id: Option<String>,
}

impl StreamState {
    fn refill(&mut self) -> Result<(), String> {
        let __c1 = self.store.events_after_id(self.last_id, REPLAY_LIMIT);
        let mut events = __c1.map_err(|e| e.to_string())?;
        if let Some(sid) = &self.session_id {
            events.retain(|e| &e.session_id == sid);
        }
        self.buffered.extend(events);
        Ok(())
    }
}

fn parse_last_event_id(req: &Request) -> Result<Option<i64>, Response> {
    let Some(raw) = req.header("last-event-id") else {
        return Ok(None);
    };
    raw.trim()
        .parse::<i64>()
        .map(Some)
        .map_err(|_| err_response(400, "invalid Last-Event-ID header"))
}

/// One SSE frame, byte-identical to axum's `Event` (id, event, data).
fn sse_frame(ev: &Event) -> String {
    let value = agui_event(ev);
    let ty = sval_opt(&value, "type").unwrap_or("CUSTOM");
    format!("id: {}\nevent: {ty}\ndata: {value}\n\n", ev.id)
}

async fn write_frame(stream: &mut TcpStream, frame: &str) -> std::io::Result<()> {
    stream.write_all(frame.as_bytes()).await?;
    stream.flush().await
}

pub(crate) async fn stream_handler(
    stream: &mut TcpStream,
    state: &HttpState,
    req: &Request,
    origin: Option<&str>,
    head_only: bool,
) {
    let store = match state.store() {
        Ok(s) => s,
        Err(resp) => return send(stream, resp, origin, head_only).await,
    };
    let header_cursor = match parse_last_event_id(req) {
        Ok(c) => c,
        Err(resp) => return send(stream, resp, origin, head_only).await,
    };
    let (since_id, since_seq) = match (
        query_int::<i64>(req, "since_id"),
        query_int::<i64>(req, "since_seq"),
    ) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(r), _) | (_, Err(r)) => return send(stream, r, origin, head_only).await,
    };
    let session_id = req.query("session_id").map(str::to_owned);
    let cursor = header_cursor.or(since_id);
    if session_id.is_none() && since_seq.is_some() {
        let resp = err_response(
            400,
            "since_seq is a per-session cursor: pass session_id with since_seq, \
             or resume the global stream with Last-Event-ID / since_id",
        );
        return send(stream, resp, origin, head_only).await;
    }
    // Subscribe BEFORE replay (subscribe_since ordering): anything
    // committed during replay lands in the live ring too and is
    // deduplicated by global id below.
    let live = store.subscribe();
    let (canonical, replay) = if let Some(sid) = &session_id {
        let summary = match store.session_summary(sid) {
            Ok(Some(s)) => s,
            Ok(None) => {
                let resp = err_response(404, format!("unknown session: {sid}"));
                return send(stream, resp, origin, head_only).await;
            }
            Err(e) => return send(stream, store_err(e), origin, head_only).await,
        };
        let since_seq = since_seq.unwrap_or(0);
        match store.events_after_seq(&summary.id, since_seq, REPLAY_LIMIT) {
            Ok(mut events) => {
                if let Some(after) = cursor {
                    events.retain(|e| e.id > after);
                }
                (Some(summary.id), events)
            }
            Err(e) => return send(stream, store_err(e), origin, head_only).await,
        }
    } else {
        match store.events_after_id(cursor.unwrap_or(0), REPLAY_LIMIT) {
            Ok(events) => (None, events),
            Err(e) => return send(stream, store_err(e), origin, head_only).await,
        }
    };
    let last_id = replay.last().map_or_else(|| cursor.unwrap_or(0), |e| e.id);
    let mut st = StreamState {
        store,
        live,
        buffered: replay.into(),
        last_id,
        session_id: canonical,
    };
    let mut headers: Vec<(&str, &str)> = vec![
        ("content-type", "text/event-stream"),
        ("cache-control", "no-cache"),
    ];
    if let Some(origin) = origin {
        headers.extend(cors_headers(origin));
    }
    if write_head(stream, 200, &headers).await.is_err() || head_only {
        return;
    }
    let heartbeat = state.heartbeat();
    loop {
        if let Some(ev) = st.buffered.pop_front() {
            st.last_id = st.last_id.max(ev.id);
            if write_frame(stream, &sse_frame(&ev)).await.is_err() {
                return;
            }
            continue;
        }
        tokio::select! {
            () = tokio::time::sleep(heartbeat) => {
                if write_frame(stream, ": heartbeat\n\n").await.is_err() {
                    return;
                }
            }
            msg = st.live.recv() => match msg {
                Ok(ev) => {
                    if ev.id <= st.last_id {
                        continue;
                    }
                    if let Some(sid) = &st.session_id
                        && &ev.session_id != sid
                    {
                        continue;
                    }
                    st.last_id = ev.id;
                    if write_frame(stream, &sse_frame(&ev)).await.is_err() {
                        return;
                    }
                }
                Err(HubRecvError::Lagged(_)) => {
                    if st.refill().is_err() {
                        return;
                    }
                }
                Err(HubRecvError::Closed) => return,
                Err(HubRecvError::Empty) => unreachable!("async recv never yields Empty"),
            }
        }
    }
}
