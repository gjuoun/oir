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
//! - Heartbeat: axum `KeepAlive` comment frames (`: heartbeat`) at the
//!   configured interval keep idle streams alive.

use std::collections::VecDeque;

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use super::http::{HttpState, err_response};
use super::http_shapes::agui_event;
use crate::kernel::store::{Event, HubReceiver, HubRecvError, Store};

const REPLAY_LIMIT: usize = 10_000;

#[derive(Debug, Deserialize)]
pub(crate) struct StreamQuery {
    pub since_id: Option<i64>,
    pub since_seq: Option<i64>,
    pub session_id: Option<String>,
}

struct StreamState {
    store: Store,
    live: HubReceiver,
    buffered: VecDeque<Event>,
    last_id: i64,
    session_id: Option<String>,
}

fn sse_frame(ev: &Event) -> SseEvent {
    let value = agui_event(ev);
    let ty = value
        .get("type")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("CUSTOM")
        .to_owned();
    SseEvent::default()
        .id(ev.id.to_string())
        .event(ty)
        .data(value.to_string())
}

impl StreamState {
    fn refill(&mut self) -> Result<(), String> {
        let mut events = self
            .store
            .events_after_id(self.last_id, REPLAY_LIMIT)
            .map_err(|e| e.to_string())?;
        if let Some(sid) = &self.session_id {
            events.retain(|e| &e.session_id == sid);
        }
        self.buffered.extend(events);
        Ok(())
    }
}

fn parse_last_event_id(headers: &HeaderMap) -> Result<Option<i64>, Response> {
    let Some(raw) = headers.get("last-event-id") else {
        return Ok(None);
    };
    let raw = raw
        .to_str()
        .map_err(|_| err_response(StatusCode::BAD_REQUEST, "invalid Last-Event-ID header"))?;
    raw.trim()
        .parse::<i64>()
        .map(Some)
        .map_err(|_| err_response(StatusCode::BAD_REQUEST, "invalid Last-Event-ID header"))
}

pub(crate) async fn stream_handler(
    State(state): State<HttpState>,
    headers: HeaderMap,
    Query(query): Query<StreamQuery>,
) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(resp) => return resp,
    };
    let header_cursor = match parse_last_event_id(&headers) {
        Ok(c) => c,
        Err(resp) => return resp,
    };
    let cursor = header_cursor.or(query.since_id);
    if query.session_id.is_none() && query.since_seq.is_some() && cursor.is_none() {
        return err_response(
            StatusCode::BAD_REQUEST,
            "since_seq is a per-session cursor: pass session_id with since_seq, \
             or resume the global stream with Last-Event-ID / since_id",
        );
    }
    // Subscribe BEFORE replay (subscribe_since ordering): anything
    // committed during replay lands in the live ring too and is
    // deduplicated by global id below.
    let live = store.subscribe();
    let (canonical, replay) = if let Some(sid) = &query.session_id {
        let summary = match store.session_summary(sid) {
            Ok(Some(s)) => s,
            Ok(None) => {
                return err_response(StatusCode::NOT_FOUND, format!("unknown session: {sid}"));
            }
            Err(e) => {
                return err_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("store error: {e}"),
                );
            }
        };
        let since_seq = query.since_seq.unwrap_or(0);
        match store.events_after_seq(&summary.id, since_seq, REPLAY_LIMIT) {
            Ok(mut events) => {
                if let Some(after) = cursor {
                    events.retain(|e| e.id > after);
                }
                (Some(summary.id), events)
            }
            Err(e) => {
                return err_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("store error: {e}"),
                );
            }
        }
    } else {
        match store.events_after_id(cursor.unwrap_or(0), REPLAY_LIMIT) {
            Ok(events) => (None, events),
            Err(e) => {
                return err_response(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("store error: {e}"),
                );
            }
        }
    };
    let last_id = replay.last().map_or_else(|| cursor.unwrap_or(0), |e| e.id);
    let initial = StreamState {
        store,
        live,
        buffered: replay.into(),
        last_id,
        session_id: canonical,
    };
    let stream = futures_util::stream::unfold(initial, |mut st| async move {
        loop {
            if let Some(ev) = st.buffered.pop_front() {
                st.last_id = st.last_id.max(ev.id);
                return Some((Ok::<SseEvent, std::convert::Infallible>(sse_frame(&ev)), st));
            }
            match st.live.recv().await {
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
                    return Some((Ok::<SseEvent, std::convert::Infallible>(sse_frame(&ev)), st));
                }
                Err(HubRecvError::Lagged(_)) => {
                    if st.refill().is_err() {
                        return None;
                    }
                }
                Err(HubRecvError::Closed) => return None,
                Err(HubRecvError::Empty) => unreachable!("async recv never yields Empty"),
            }
        }
    });
    let heartbeat = state.heartbeat();
    Sse::new(stream)
        .keep_alive(KeepAlive::new().interval(heartbeat).text("heartbeat"))
        .into_response()
}
