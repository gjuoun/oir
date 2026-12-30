//! Static UI serving tests (feature `ui`): unauthenticated page and
//! assets, 401 preserved for `/api/*`, 404 (never index) for unknowns.

use super::tests::{Fixture, get, request};

fn known_js() -> String {
    // index.html references the hashed app/runtime bundles; any exact
    // embedded key works. LICENSES.txt is a stable non-hashed name.
    "browser.bda84172ce/bootstrap.js".to_owned()
}

#[test]
fn index_without_token_is_200_html_and_token_free() {
    let f = Fixture::new();
    let (h, body) = get(f.port(), "/", false);
    assert!(h.contains("200"), "{h}");
    assert!(
        h.to_ascii_lowercase().contains("content-type: text/html"),
        "{h}"
    );
    assert!(body.contains("<html"), "{body}");
    assert!(!body.contains("test-token"), "server must not inject token");
}

#[test]
fn known_asset_without_token_is_200_with_mime() {
    let f = Fixture::new();
    let (h, body) = get(f.port(), &format!("/{}", known_js()), false);
    assert!(h.contains("200"), "{h}");
    assert!(
        h.to_ascii_lowercase()
            .contains("content-type: text/javascript"),
        "{h}"
    );
    assert_ne!(body, "");
}

#[test]
fn unknown_static_path_is_404_not_index() {
    let f = Fixture::new();
    let (h, body) = get(f.port(), "/no-such-asset.js", false);
    assert!(h.contains("404"), "{h}");
    assert!(!body.contains("<html"), "{body}");
}

#[test]
fn api_without_token_still_401_and_unknown_api_404() {
    let f = Fixture::new();
    let (h, _) = get(f.port(), "/api/sessions", false);
    assert!(h.contains("401"), "{h}");
    let (h2, b2) = get(f.port(), "/api/nope", true);
    assert!(h2.contains("404"), "{h2}");
    assert!(!b2.contains("<html"), "{b2}");
    let (h3, b3) = get(f.port(), "/api/nope", false);
    assert!(h3.contains("404"), "{h3}");
    assert!(!b3.contains("<html"), "{b3}");
}

fn method(port: u16, m: &str, path: &str) -> (String, String) {
    request(
        port,
        &format!(
            "{m} {path} HTTP/1.1\r\nhost: 127.0.0.1\r\ncontent-length: 0\r\nconnection: close\r\n\r\n"
        ),
    )
}

#[test]
fn non_get_to_static_paths_is_405_not_asset_bytes() {
    let f = Fixture::new();
    for (m, path) in [
        ("POST", "/"),
        ("PUT", "/"),
        ("DELETE", "/"),
        ("POST", &format!("/{}", known_js())),
        ("DELETE", &format!("/{}", known_js())),
    ] {
        let (h, body) = method(f.port(), m, path);
        assert!(h.contains("405"), "{m} {path} -> {h}");
        assert!(!body.contains("<html"), "{m} {path} body={body}");
    }
}

#[test]
fn head_to_static_path_is_200() {
    let f = Fixture::new();
    let (h, _) = method(f.port(), "HEAD", "/");
    assert!(h.contains("200"), "{h}");
    assert!(
        h.to_ascii_lowercase().contains("content-type: text/html"),
        "{h}"
    );
}
