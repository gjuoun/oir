//! axum Router for the loopback observation API: route table,
//! auth/method/OPTIONS guard, health/version metadata, static fallback.

use axum::Router;
use axum::extract::{Request, State};
use axum::http::{Method, header};
use axum::response::Response as AxumResponse;
use axum::routing::any;

use super::http::{
    HttpState, err_response, get_events, get_jobs, get_session, list_sessions, request_query,
};
use super::http_meta;
use super::http_stream;
use super::http_wire::{Response, decode, loopback_origin};

pub(crate) fn router(state: HttpState) -> Router {
    Router::new()
        .route("/api/sessions", any(sessions))
        .route("/api/sessions/{id}", any(session))
        .route("/api/sessions/{id}/events", any(events))
        .route("/api/sessions/{id}/events/", any(events))
        .route("/api/sessions/{id}/events/{*rest}", any(events))
        .route("/api/sessions/{id}/jobs", any(jobs))
        .route("/api/sessions/{id}/jobs/", any(jobs))
        .route("/api/sessions/{id}/jobs/{*rest}", any(jobs))
        .route("/api/stream", any(stream))
        .route("/api/health", any(health))
        .route("/api/version", any(version))
        .fallback(fallback)
        .with_state(state)
}

fn origin_of(req: &Request) -> Option<String> {
    let raw = req
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok());
    loopback_origin(raw)
}

fn path_id(req: &Request) -> String {
    let path = req.uri().path();
    let seg = path
        .strip_prefix('/')
        .map_or("", |p| p)
        .split('/')
        .nth(2)
        .unwrap_or("");
    decode(seg, false)
}

/// Shared API guard: OPTIONS preflight (before auth), Bearer auth
/// (before method checks), then GET/HEAD only.
fn guard(state: &HttpState, req: &Request) -> Result<(Method, Option<String>), AxumResponse> {
    let origin = origin_of(req);
    let method = req.method().clone();
    if method == Method::OPTIONS {
        let resp = Response::new(204, Vec::new()).into_axum(origin.as_deref(), false);
        return Err(resp);
    }
    if !state.authorized(req.headers()) {
        let mut resp = err_response(401, "unauthorized");
        resp.set("www-authenticate", "Bearer");
        return Err(resp.into_axum(origin.as_deref(), false));
    }
    if method != Method::GET && method != Method::HEAD {
        let resp = err_response(405, "method not allowed");
        return Err(resp.into_axum(origin.as_deref(), false));
    }
    Ok((method, origin))
}

async fn sessions(State(state): State<HttpState>, req: Request) -> AxumResponse {
    let (method, origin) = match guard(&state, &req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let resp = list_sessions(&state, &request_query(&req));
    resp.into_axum(origin.as_deref(), method == Method::HEAD)
}

async fn session(State(state): State<HttpState>, req: Request) -> AxumResponse {
    let id = path_id(&req);
    if id.is_empty() {
        return serve_fallback(&req);
    }
    let (method, origin) = match guard(&state, &req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    get_session(&state, &id).into_axum(origin.as_deref(), method == Method::HEAD)
}

async fn events(State(state): State<HttpState>, req: Request) -> AxumResponse {
    let id = path_id(&req);
    if id.is_empty() {
        return serve_fallback(&req);
    }
    let (method, origin) = match guard(&state, &req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let resp = get_events(&state, &id, &request_query(&req));
    resp.into_axum(origin.as_deref(), method == Method::HEAD)
}

async fn jobs(State(state): State<HttpState>, req: Request) -> AxumResponse {
    let id = path_id(&req);
    if id.is_empty() {
        return serve_fallback(&req);
    }
    let (method, origin) = match guard(&state, &req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    get_jobs(&state, &id).into_axum(origin.as_deref(), method == Method::HEAD)
}

async fn stream(State(state): State<HttpState>, req: Request) -> AxumResponse {
    let (method, origin) = match guard(&state, &req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    let head_only = method == Method::HEAD;
    http_stream::stream_response(&state, &req, origin.as_deref(), head_only)
}

async fn health(State(state): State<HttpState>, req: Request) -> AxumResponse {
    let (method, origin) = match guard(&state, &req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    http_meta::health().into_axum(origin.as_deref(), method == Method::HEAD)
}

async fn version(State(state): State<HttpState>, req: Request) -> AxumResponse {
    let (method, origin) = match guard(&state, &req) {
        Ok(v) => v,
        Err(r) => return r,
    };
    http_meta::version().into_axum(origin.as_deref(), method == Method::HEAD)
}

async fn fallback(req: Request) -> AxumResponse {
    serve_fallback(&req)
}

fn serve_fallback(req: &Request) -> AxumResponse {
    let origin = origin_of(req);
    let method = req.method().clone();
    if method == Method::OPTIONS {
        let resp = Response::new(204, Vec::new());
        return resp.into_axum(origin.as_deref(), false);
    }
    let resp = super::ui_assets::serve_fallback(method.as_str(), req.uri().path());
    resp.into_axum(origin.as_deref(), method == Method::HEAD)
}
