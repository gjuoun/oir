//! Loopback-only, read-only HTTP observation API (axum 0.8, OIR-190).
//!
//! Routes (all GET, bearer-token auth, no writes, no TLS):
//! - `GET /api/sessions` — session summaries
//! - `GET /api/sessions/{id}` — one session summary
//! - `GET /api/sessions/{id}/events?since_seq=&limit=` — per-session
//!   events by seq cursor (seq > since_seq, ascending pages)
//! - `GET /api/sessions/{id}/jobs` — job tree under a root session
//! - `GET /api/stream` — global SSE stream (see `http_stream` for the
//!   global-id vs per-session-seq cursor split)
//!
//! The handler resolves the shared `Store` per request through the
//! injected source (daemon wiring: `Shared::store` over the daemon
//! config dir's default config). Auth fails closed with 401.
//!
//! With `--features ui` an unauthenticated fallback (`ui_assets`)
//! serves the embedded panel at `/` and its static subresources;
//! unknown paths (incl. unknown `/api/*`) 404 there, never index.

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Path, Query, Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use super::http_shapes::{event_json, job_json, summary_json, tree_node_json};
use super::http_stream::stream_handler;
use crate::kernel::store::{SessionSummary, Store};

/// Resolves the store for one request (daemon: shared store over the
/// default config; tests: a fixed in-memory store).
pub(crate) type StoreSource = Arc<dyn Fn() -> Result<Store, String> + Send + Sync>;

#[derive(Clone)]
pub(crate) struct HttpState {
    token: Arc<String>,
    source: StoreSource,
    heartbeat: Duration,
}

impl HttpState {
    pub(crate) fn new(token: String, source: StoreSource) -> Self {
        HttpState {
            token: Arc::new(token),
            source,
            heartbeat: Duration::from_secs(15),
        }
    }

    /// Test/state factory over one fixed store clone.
    #[cfg(test)]
    pub(crate) fn from_store(store: Store, token: impl Into<String>) -> Self {
        let source: StoreSource = Arc::new(move || Ok(store.clone()));
        Self::new(token.into(), source)
    }

    #[cfg(test)]
    pub(crate) fn with_heartbeat(mut self, heartbeat: Duration) -> Self {
        self.heartbeat = heartbeat;
        self
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    pub(crate) fn heartbeat(&self) -> Duration {
        self.heartbeat
    }

    pub(crate) fn store(&self) -> Result<Store, Response> {
        (self.source)().map_err(|e| {
            err_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("store unavailable: {e}"),
            )
        })
    }

    fn authorized(&self, headers: &HeaderMap) -> bool {
        let expected = format!("Bearer {}", self.token);
        headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v == expected)
    }
}

pub(crate) fn err_response(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

fn store_err(e: impl std::fmt::Display) -> Response {
    err_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        format!("store error: {e}"),
    )
}

#[derive(Debug, Deserialize)]
pub(crate) struct ListQuery {
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize)]
pub(crate) struct EventsQuery {
    pub since_seq: Option<i64>,
    pub limit: Option<usize>,
}

fn clamp_limit(limit: Option<usize>, default: usize) -> usize {
    limit.unwrap_or(default).clamp(1, 1000)
}

async fn list_sessions(State(state): State<HttpState>, Query(query): Query<ListQuery>) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    match store.list_sessions(clamp_limit(query.limit, 100)) {
        Ok(rows) => {
            let sessions: Vec<_> = rows
                .iter()
                .map(|s| summary_json(&SessionSummary::from(s.clone())))
                .collect();
            Json(json!({ "sessions": sessions, "count": rows.len() })).into_response()
        }
        Err(e) => store_err(e),
    }
}

async fn get_session(State(state): State<HttpState>, Path(id): Path<String>) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    match store.session_summary(&id) {
        Ok(Some(s)) => Json(summary_json(&s)).into_response(),
        Ok(None) => err_response(StatusCode::NOT_FOUND, format!("unknown session: {id}")),
        Err(e) => store_err(e),
    }
}

async fn get_events(
    State(state): State<HttpState>,
    Path(id): Path<String>,
    Query(query): Query<EventsQuery>,
) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    // Unknown session is a 404, not an empty page.
    match store.session_summary(&id) {
        Ok(Some(_)) => {}
        Ok(None) => return err_response(StatusCode::NOT_FOUND, format!("unknown session: {id}")),
        Err(e) => return store_err(e),
    }
    let since_seq = query.since_seq.unwrap_or(0);
    match store.history_events(&id, since_seq, clamp_limit(query.limit, 100)) {
        Ok(page) => Json(json!({
            "session_id": page.next_cursor.session_id,
            "since_seq": since_seq,
            "events": page.events.iter().map(event_json).collect::<Vec<_>>(),
            "next_since_seq": page.next_cursor.seq,
            "has_more": page.has_more,
        }))
        .into_response(),
        Err(e) => store_err(e),
    }
}

async fn get_jobs(State(state): State<HttpState>, Path(id): Path<String>) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    match store.job_tree(&id) {
        Ok(tree) if tree.root.is_some() => Json(json!({
            "root_session": tree.root_session,
            "root": tree.root.as_ref().map(summary_json),
            "sessions": tree.sessions.iter().map(summary_json).collect::<Vec<_>>(),
            "jobs": tree.jobs.iter().map(job_json).collect::<Vec<_>>(),
            "tree": tree.tree.iter().map(tree_node_json).collect::<Vec<_>>(),
        }))
        .into_response(),
        Ok(_) => err_response(StatusCode::NOT_FOUND, format!("unknown session: {id}")),
        Err(e) => store_err(e),
    }
}

async fn require_auth(State(state): State<HttpState>, req: Request, next: Next) -> Response {
    if state.authorized(req.headers()) {
        return next.run(req).await;
    }
    let mut resp = err_response(StatusCode::UNAUTHORIZED, "unauthorized");
    resp.headers_mut().insert(
        header::WWW_AUTHENTICATE,
        axum::http::HeaderValue::from_static("Bearer"),
    );
    resp
}

/// Dev CORS: reflect loopback origins only (localhost / 127.0.0.1 / ::1);
/// preflight `OPTIONS` is answered here so browsers can ask before auth.
fn loopback_origin(headers: &HeaderMap) -> Option<String> {
    let origin = headers.get(header::ORIGIN)?.to_str().ok()?;
    let host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))?;
    let host = host.split(['/', ':']).next().unwrap_or("");
    // IPv6 literal [::1]:port — the split above yields "[::1]" before ':'.
    if matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1") {
        Some(origin.to_owned())
    } else {
        None
    }
}

fn cors_headers(resp: &mut Response, origin: &str) {
    if let Ok(v) = axum::http::HeaderValue::from_str(origin) {
        resp.headers_mut()
            .insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, v);
    }
    resp.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        axum::http::HeaderValue::from_static("GET, OPTIONS"),
    );
    resp.headers_mut().insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        axum::http::HeaderValue::from_static("authorization, content-type, last-event-id"),
    );
    resp.headers_mut()
        .insert(header::VARY, axum::http::HeaderValue::from_static("Origin"));
}

async fn cors(req: Request, next: Next) -> Response {
    let origin = loopback_origin(req.headers());
    if req.method() == axum::http::Method::OPTIONS {
        let mut resp = StatusCode::NO_CONTENT.into_response();
        if let Some(origin) = origin.as_deref() {
            cors_headers(&mut resp, origin);
        }
        return resp;
    }
    let mut resp = next.run(req).await;
    if let Some(origin) = origin.as_deref() {
        cors_headers(&mut resp, origin);
    }
    resp
}

/// Builds the router: read-only API behind Bearer auth (inner),
/// unauthenticated static fallback (`ui_assets`, outside auth), and
/// CORS outermost so preflight is answered without a token.
pub(crate) fn router(state: HttpState) -> Router<()> {
    let api = Router::new()
        .route("/api/sessions", get(list_sessions))
        .route("/api/sessions/{id}", get(get_session))
        .route("/api/sessions/{id}/events", get(get_events))
        .route("/api/sessions/{id}/jobs", get(get_jobs))
        .route("/api/stream", get(stream_handler))
        .layer(middleware::from_fn_with_state(state.clone(), require_auth));
    Router::new()
        .merge(api)
        .fallback(super::ui_assets::serve_fallback)
        .layer(middleware::from_fn(cors))
        .with_state(state)
}

#[cfg(test)]
#[path = "tests/http.rs"]
mod tests;
#[cfg(test)]
#[path = "tests/http_sse.rs"]
mod tests_sse;

#[cfg(all(test, feature = "ui"))]
#[path = "tests/http_ui.rs"]
mod tests_ui;
