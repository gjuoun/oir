//! Embedded static web UI serving (feature `ui`, OIR-193).
//!
//! Assets come from `apps/oir/assets/ui/` (see `ui_assets_table` for
//! the repackage command) and are served byte-for-byte: the server
//! never injects the bearer token (or anything else) into pages — the
//! token reaches the browser only via the `/#token=` URL fragment
//! printed by `oir ui`. Lookup is exact-path against the embedded
//! table; unknown paths (including unknown `/api/*`) are 404, never
//! an SPA fallback to `index.html`.

use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};

#[cfg(feature = "ui")]
#[path = "ui_assets_table.rs"]
mod table;

/// Normalizes a request path to an embedded asset key, rejecting
/// traversal-shaped input. `"/"` and `"/index.html"` map to the entry
/// page; anything else must match a table key exactly.
fn asset_key(path: &str) -> Option<&str> {
    let lower = path.to_ascii_lowercase();
    if path.contains("..") || path.contains('\\') || lower.contains("%2e") || lower.contains("%5c")
    {
        return None;
    }
    let trimmed = path.strip_prefix('/').unwrap_or(path);
    if trimmed.is_empty() {
        Some("index.html")
    } else {
        Some(trimmed)
    }
}

fn lookup(key: &str) -> Option<&'static [u8]> {
    #[cfg(feature = "ui")]
    {
        table::ENTRIES
            .iter()
            .find(|(name, _)| *name == key)
            .map(|(_, bytes)| *bytes)
    }
    #[cfg(not(feature = "ui"))]
    {
        let _ = key;
        None
    }
}

fn content_type(key: &str) -> &'static str {
    if let Some(ext) = key.rsplit('.').next() {
        return match ext {
            "html" => "text/html; charset=utf-8",
            "js" | "mjs" => "text/javascript; charset=utf-8",
            "css" => "text/css; charset=utf-8",
            "json" => "application/json",
            "webmanifest" => "application/manifest+json",
            "svg" => "image/svg+xml",
            "woff2" => "font/woff2",
            "txt" => "text/plain; charset=utf-8",
            "wasm" => "application/wasm",
            _ => "application/octet-stream",
        };
    }
    "application/octet-stream"
}

/// Fallback handler for every unmatched path: embedded static asset
/// when the `ui` feature is on, otherwise (and for unknown `/api/*`
/// always) a JSON 404. Registered outside the Bearer layer so browser
/// navigation — which cannot send `Authorization` — can load the page
/// and its subresources; `/api/*` routes stay behind auth.
pub(crate) async fn serve_fallback(method: Method, uri: Uri) -> Response {
    // Static fallback is GET-only (HEAD allowed): it must never answer
    // a write-shaped request with asset bytes just because the path
    // happens to match an embedded file.
    if method != Method::GET && method != Method::HEAD {
        return super::http::err_response(StatusCode::METHOD_NOT_ALLOWED, "method not allowed");
    }
    let path = uri.path();
    if path == "/api" || path.starts_with("/api/") {
        return super::http::err_response(StatusCode::NOT_FOUND, "not found");
    }
    let Some(key) = asset_key(path) else {
        return super::http::err_response(StatusCode::NOT_FOUND, "not found");
    };
    match lookup(key) {
        Some(bytes) => (
            StatusCode::OK,
            [(header::CONTENT_TYPE, content_type(key))],
            bytes,
        )
            .into_response(),
        None => super::http::err_response(StatusCode::NOT_FOUND, "not found"),
    }
}

#[cfg(test)]
mod tests {
    use super::{asset_key, content_type};

    #[test]
    fn keys_normalize_and_reject_escapes() {
        assert_eq!(asset_key("/"), Some("index.html"));
        assert_eq!(asset_key("/index.html"), Some("index.html"));
        assert_eq!(asset_key("/nsh.js"), Some("nsh.js"));
        assert_eq!(asset_key("/../daemon.json"), None);
        assert_eq!(asset_key("/a/%2e%2e/b"), None);
        assert_eq!(asset_key("/a\\b"), None);
    }

    #[test]
    fn content_types_by_extension() {
        assert!(content_type("index.html").starts_with("text/html"));
        assert!(content_type("app.js").starts_with("text/javascript"));
        assert!(content_type("x.css").starts_with("text/css"));
        assert!(content_type("x.wasm").starts_with("application/wasm"));
        assert_eq!(content_type("x.bin"), "application/octet-stream");
    }
}
