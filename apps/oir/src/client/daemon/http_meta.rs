//! Health and version metadata routes (`GET /api/health`,
//! `GET /api/version`), reporting the daemon protocol version.

use serde_json::json;

use super::http_wire::Response;
use super::proto::VERSION;

pub(crate) fn health() -> Response {
    Response::json(200, &json!({ "status": "ok", "version": VERSION }))
}

pub(crate) fn version() -> Response {
    Response::json(200, &json!({ "version": VERSION }))
}
