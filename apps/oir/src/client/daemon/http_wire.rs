//! HTTP wire helpers for the loopback observation API: buffered response
//! shape, query parsing, percent-decoding, and loopback-origin CORS
//! headers. The HTTP transport itself is axum (see `http_route`).

use axum::body::Body;
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use axum::response::Response as AxumResponse;
use serde_json::Value;

/// A buffered response (status, headers, body), converted to an axum
/// response at the edge.
pub(crate) struct Response {
    pub(crate) status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Response {
    pub(crate) fn new(status: u16, body: Vec<u8>) -> Self {
        Response {
            status,
            headers: Vec::new(),
            body,
        }
    }

    pub(crate) fn json(status: u16, value: &Value) -> Self {
        let mut resp = Self::new(status, value.to_string().into_bytes());
        resp.set("content-type", "application/json");
        resp
    }

    pub(crate) fn bytes(status: u16, content_type: &str, body: Vec<u8>) -> Self {
        let mut resp = Self::new(status, body);
        resp.set("content-type", content_type);
        resp
    }

    pub(crate) fn set(&mut self, name: &str, value: impl Into<String>) {
        let value = value.into();
        if let Some(slot) = self.headers.iter_mut().find(|(n, _)| n == name) {
            slot.1 = value;
        } else {
            self.headers.push((name.to_owned(), value));
        }
    }

    /// Applies loopback-origin CORS and converts to an axum response.
    /// `head_only` (HEAD) keeps headers and content-length without body.
    pub(crate) fn into_axum(self, origin: Option<&str>, head_only: bool) -> AxumResponse {
        let mut resp = AxumResponse::new(Body::empty());
        if let Ok(status) = StatusCode::from_u16(self.status) {
            *resp.status_mut() = status;
        }
        let headers = resp.headers_mut();
        for (name, value) in &self.headers {
            insert_header(headers, name, value);
        }
        if self.status != 204 {
            let len = self.body.len().to_string();
            insert_header(headers, "content-length", &len);
        }
        if let Some(origin) = origin {
            apply_cors(headers, origin);
        }
        if !head_only && !self.body.is_empty() {
            *resp.body_mut() = Body::from(self.body);
        }
        resp
    }
}

fn insert_header(headers: &mut HeaderMap, name: &str, value: &str) {
    if let (Ok(n), Ok(v)) = (
        HeaderName::from_bytes(name.as_bytes()),
        HeaderValue::from_str(value),
    ) {
        headers.insert(n, v);
    }
}

/// Parses a raw query string into decoded (key, value) pairs, keeping
/// duplicates in order and decoding `+` as space.
pub(crate) fn parse_query(raw: &str) -> Vec<(String, String)> {
    raw.split('&')
        .filter(|pair| !pair.is_empty())
        .map(|pair| match pair.split_once('=') {
            Some((k, v)) => (decode(k, true), decode(v, true)),
            None => (decode(pair, true), String::new()),
        })
        .collect()
}

/// First value for `key` in a parsed query, matching the old wire layer.
pub(crate) fn query_get<'a>(query: &'a [(String, String)], key: &str) -> Option<&'a str> {
    query
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Percent-decodes a URL component; `plus_as_space` is true for query
/// keys/values (form encoding) and false for path segments.
pub(crate) fn decode(raw: &str, plus_as_space: bool) -> String {
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' if plus_as_space => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                    out.push(hi * 16 + lo);
                    i += 3;
                } else {
                    out.push(bytes[i]);
                    i += 1;
                }
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Dev CORS: reflect loopback origins only (localhost / 127.0.0.1 / ::1);
/// preflight `OPTIONS` is answered by the router so browsers can ask
/// before auth. Authorities with userinfo (`@`) are rejected, and a
/// bracketed IPv6 host may only be followed by an empty string or `:port`.
pub(crate) fn loopback_origin(origin: Option<&str>) -> Option<String> {
    let origin = origin?;
    let rest = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"))?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.contains('@') {
        return None;
    }
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        let (inside, after) = bracketed.split_once(']')?;
        let port_ok = after.is_empty()
            || after
                .strip_prefix(':')
                .is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
        if inside != "::1" || !port_ok {
            return None;
        }
        "[::1]"
    } else if authority == "::1" {
        "::1"
    } else {
        authority.split(':').next().unwrap_or("")
    };
    matches!(host, "localhost" | "127.0.0.1" | "[::1]" | "::1").then(|| origin.to_owned())
}

/// CORS response headers for a reflected loopback origin.
pub(crate) fn cors_headers(origin: &str) -> [(&'static str, &str); 4] {
    [
        ("access-control-allow-origin", origin),
        ("access-control-allow-methods", "GET, OPTIONS"),
        (
            "access-control-allow-headers",
            "authorization, content-type, last-event-id",
        ),
        ("vary", "Origin"),
    ]
}

/// Inserts the loopback CORS headers into an axum header map.
pub(crate) fn apply_cors(headers: &mut HeaderMap, origin: &str) {
    for (name, value) in cors_headers(origin) {
        insert_header(headers, name, value);
    }
}
