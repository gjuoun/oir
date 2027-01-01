//! Embedded static web UI serving (feature `ui`, OIR-193).
//!
//! Assets come from `apps/oir/assets/ui/` (see `ui_assets_table` for
//! the repackage command) and are served byte-for-byte: the server
//! never injects the bearer token (or anything else) into pages — the
//! token reaches the browser only via the `/#token=` URL fragment
//! printed by `oir ui`. Lookup is exact-path against the embedded
//! table; unknown paths (including unknown `/api/*`) are 404, never
//! an SPA fallback to `index.html`.

use super::http_wire::Response;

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
pub(crate) fn serve_fallback(method: &str, path: &str) -> Response {
    // Static fallback is GET-only (HEAD allowed): it must never answer
    // a write-shaped request with asset bytes just because the path
    // happens to match an embedded file.
    if method != "GET" && method != "HEAD" {
        return super::http::err_response(405, "method not allowed");
    }
    if path == "/api" || path.starts_with("/api/") {
        return super::http::err_response(404, "not found");
    }
    let Some(key) = asset_key(path) else {
        return super::http::err_response(404, "not found");
    };
    match lookup(key) {
        Some(bytes) => Response::bytes(200, content_type(key), bytes.to_vec()),
        None => super::http::err_response(404, "not found"),
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/client/daemon/ui_assets_inline_tests.rs"]
mod tests;
