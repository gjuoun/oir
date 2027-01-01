//! Loopback-only, read-only HTTP observation API (hand-rolled HTTP/1.1).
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

use serde_json::json;
use tokio::net::TcpStream;

use super::http_shapes::{event_json, job_json, summary_json, tree_node_json};
use super::http_wire::{Request, Response, cors_headers, loopback_origin};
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
        (self.source)().map_err(|e| err_response(500, format!("store unavailable: {e}")))
    }

    fn authorized(&self, req: &Request) -> bool {
        let expected = format!("Bearer {}", self.token);
        req.header("authorization") == Some(expected.as_str())
    }
}

pub(crate) fn err_response(status: u16, message: impl Into<String>) -> Response {
    Response::json(status, &json!({ "error": message.into() }))
}

pub(crate) fn store_err(e: impl std::fmt::Display) -> Response {
    err_response(500, format!("store error: {e}"))
}

pub(crate) fn query_int<T: std::str::FromStr>(
    req: &Request,
    key: &str,
) -> Result<Option<T>, Response> {
    match req.query(key) {
        Some(raw) => raw
            .parse::<T>()
            .map(Some)
            .map_err(|_| err_response(400, "invalid query")),
        None => Ok(None),
    }
}

fn clamp_limit(limit: Option<usize>, default: usize) -> usize {
    limit.unwrap_or(default).clamp(1, 1000)
}

fn list_sessions(state: &HttpState, req: &Request) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    let limit = match query_int::<usize>(req, "limit") {
        Ok(v) => clamp_limit(v, 100),
        Err(r) => return r,
    };
    match store.list_sessions(limit) {
        Ok(rows) => {
            let sessions: Vec<_> = rows
                .iter()
                .map(|s| summary_json(&SessionSummary::from(s.clone())))
                .collect();
            Response::json(200, &json!({ "sessions": sessions, "count": rows.len() }))
        }
        Err(e) => store_err(e),
    }
}

fn get_session(state: &HttpState, id: &str) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    match store.session_summary(id) {
        Ok(Some(s)) => Response::json(200, &summary_json(&s)),
        Ok(None) => err_response(404, format!("unknown session: {id}")),
        Err(e) => store_err(e),
    }
}

fn get_events(state: &HttpState, id: &str, req: &Request) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    // Unknown session is a 404, not an empty page.
    match store.session_summary(id) {
        Ok(Some(_)) => {}
        Ok(None) => return err_response(404, format!("unknown session: {id}")),
        Err(e) => return store_err(e),
    }
    let (since_seq, limit) = match (
        query_int::<i64>(req, "since_seq"),
        query_int::<usize>(req, "limit"),
    ) {
        (Ok(since), Ok(limit)) => (since.unwrap_or(0), clamp_limit(limit, 100)),
        (Err(r), _) | (_, Err(r)) => return r,
    };
    match store.history_events(id, since_seq, limit) {
        Ok(page) => Response::json(
            200,
            &json!({
                "session_id":page.next_cursor.session_id, "since_seq":since_seq,
                "events":page.events.iter().map(event_json).collect::<Vec<_>>(),
                "next_since_seq":page.next_cursor.seq, "has_more":page.has_more,
            }),
        ),
        Err(e) => store_err(e),
    }
}

fn get_jobs(state: &HttpState, id: &str) -> Response {
    let store = match state.store() {
        Ok(s) => s,
        Err(r) => return r,
    };
    match store.job_tree(id) {
        Ok(tree) if tree.root.is_some() => Response::json(
            200,
            &json!({
                "root_session":tree.root_session,
                "root":tree.root.as_ref().map(summary_json),
                "sessions":tree.sessions.iter().map(summary_json).collect::<Vec<_>>(),
                "jobs":tree.jobs.iter().map(job_json).collect::<Vec<_>>(),
                "tree":tree.tree.iter().map(tree_node_json).collect::<Vec<_>>(),
            }),
        ),
        Ok(_) => err_response(404, format!("unknown session: {id}")),
        Err(e) => store_err(e),
    }
}

fn apply_cors(resp: &mut Response, origin: Option<&str>) {
    if let Some(origin) = origin {
        for (name, value) in cors_headers(origin) {
            resp.set(name, value);
        }
    }
}

enum ApiRoute {
    Sessions,
    Session,
    Events,
    Jobs,
    Stream,
}

fn dispatch(state: &HttpState, req: &Request) -> Reply {
    let segs: Vec<&str> = req
        .path
        .strip_prefix('/')
        .map_or_else(Vec::new, |p| p.split('/').collect());
    let route = match segs.as_slice() {
        ["api", "sessions"] => Some(ApiRoute::Sessions),
        ["api", "stream"] => Some(ApiRoute::Stream),
        ["api", "sessions", sid, ..] if !sid.is_empty() => match segs.get(3).copied() {
            None => Some(ApiRoute::Session),
            Some("events") => Some(ApiRoute::Events),
            Some("jobs") => Some(ApiRoute::Jobs),
            _ => None,
        },
        _ => None,
    };
    let Some(route) = route else {
        return Reply::Response(super::ui_assets::serve_fallback(&req.method, &req.path));
    };
    if !state.authorized(req) {
        let mut resp = err_response(401, "unauthorized");
        resp.set("www-authenticate", "Bearer");
        return Reply::Response(resp);
    }
    if req.method != "GET" && req.method != "HEAD" {
        return Reply::Response(err_response(405, "method not allowed"));
    }
    let id = super::http_wire::decode(segs.get(2).copied().unwrap_or(""), false);
    Reply::Response(match route {
        ApiRoute::Sessions => list_sessions(state, req),
        ApiRoute::Session => get_session(state, &id),
        ApiRoute::Events => get_events(state, &id, req),
        ApiRoute::Jobs => get_jobs(state, &id),
        ApiRoute::Stream => return Reply::Stream,
    })
}

enum Reply {
    Response(Response),
    Stream,
}

/// Applies CORS (loopback origin only) and writes a buffered response.
pub(crate) async fn send(
    stream: &mut TcpStream,
    mut resp: Response,
    origin: Option<&str>,
    head_only: bool,
) {
    apply_cors(&mut resp, origin);
    let _ = super::http_wire::write_response(stream, &resp, head_only).await;
}

/// Serves one accepted loopback connection; always closes it afterwards.
pub(crate) async fn serve_conn(mut stream: TcpStream, state: HttpState) {
    let Some(req) = super::http_wire::read_request(&mut stream).await else {
        return;
    };
    let origin = loopback_origin(&req);
    if req.method == "OPTIONS" {
        let resp = Response::new(204, Vec::new());
        send(&mut stream, resp, origin.as_deref(), false).await;
        return;
    }
    match dispatch(&state, &req) {
        Reply::Response(resp) => {
            send(&mut stream, resp, origin.as_deref(), req.method == "HEAD").await;
        }
        Reply::Stream => {
            let head_only = req.method == "HEAD";
            super::http_stream::stream_handler(
                &mut stream,
                &state,
                &req,
                origin.as_deref(),
                head_only,
            )
            .await;
        }
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/http.rs"]
mod tests;
#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/tests/http_sse.rs"]
mod tests_sse;

#[cfg(all(test, feature = "ui"))]
#[path = "../../../tests/unit/client/daemon/tests/http_ui.rs"]
mod tests_ui;
