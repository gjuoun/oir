use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

use super::*;
use crate::kernel::catalog::{Credential, WireApi};

fn mock(responses: Vec<(u16, String)>, seen: Arc<Mutex<Vec<String>>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let addr = listener.local_addr().expect("addr");
    std::thread::spawn(move || {
        for (status, body) in responses {
            let Ok((mut sock, _)) = listener.accept() else {
                return;
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let Ok(n) = sock.read(&mut chunk) else { return };
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            seen.lock()
                .expect("lock")
                .push(String::from_utf8_lossy(&buf).into_owned());
            let resp = format!(
                "HTTP/1.1 {status} X\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(resp.as_bytes());
        }
    });
    format!("http://{addr}/v1")
}

#[test]
fn openai_compatible_fetches_ids_with_bearer() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = mock(
        vec![(200, r#"{"data":[{"id":"m1"},{"id":"m2"}]}"#.to_owned())],
        seen.clone(),
    );
    let env = BTreeMap::new();
    let ids = fetch_models(
        WireApi::Completions,
        &base,
        &Credential::ApiKey("k".to_owned()),
        &env,
    )
    .expect("fetch");
    assert_eq!(ids, vec!["m1".to_owned(), "m2".to_owned()]);
    let req = seen.lock().expect("lock")[0].to_lowercase();
    assert!(req.starts_with("get /v1/models http/1.1"), "{req}");
    assert!(req.contains("authorization: bearer k"), "{req}");
}

#[test]
fn anthropic_sends_version_and_api_key_headers() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = mock(
        vec![(200, r#"{"data":[{"id":"claude-x"}]}"#.to_owned())],
        seen.clone(),
    );
    let env = BTreeMap::new();
    let ids = fetch_models(
        WireApi::Anthropic,
        &base,
        &Credential::ApiKey("ak".to_owned()),
        &env,
    )
    .expect("fetch");
    assert_eq!(ids, vec!["claude-x".to_owned()]);
    let req = seen.lock().expect("lock")[0].to_lowercase();
    assert!(req.contains("x-api-key: ak"), "{req}");
    assert!(req.contains("anthropic-version: 2023-06-01"), "{req}");
}

#[test]
fn gemini_query_key_strips_prefix_and_never_leaks() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let body = r#"{"models":[{"name":"models/g1"},{"name":"models/g2"}]}"#.to_owned();
    let base = mock(vec![(200, body)], seen.clone());
    let env = BTreeMap::from([("GEMINI_API_KEY".to_owned(), "secret-g".to_owned())]);
    let ids = fetch_models(
        WireApi::Gemini,
        &base,
        &Credential::ApiKeyEnv("GEMINI_API_KEY".to_owned()),
        &env,
    )
    .expect("fetch");
    assert_eq!(ids, vec!["g1".to_owned(), "g2".to_owned()]);
    let req = seen.lock().expect("lock")[0].clone();
    assert!(
        req.starts_with("GET /v1/models?key=secret-g HTTP/1.1"),
        "{req}"
    );

    let seen2 = Arc::new(Mutex::new(Vec::new()));
    let base2 = mock(vec![(500, "boom".to_owned())], seen2);
    let err = fetch_models(
        WireApi::Gemini,
        &base2,
        &Credential::ApiKeyEnv("GEMINI_API_KEY".to_owned()),
        &env,
    )
    .expect_err("500 errors");
    assert!(err.contains("HTTP 500"), "{err}");
    assert!(!err.contains("secret-g"), "key must not leak: {err}");
}

#[test]
fn empty_list_missing_env_and_invalid_json_error() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let base = mock(
        vec![
            (200, r#"{"data":[]}"#.to_owned()),
            (200, "not json".to_owned()),
        ],
        seen,
    );
    let env = BTreeMap::new();
    let err = fetch_models(
        WireApi::Responses,
        &base,
        &Credential::ApiKey("k".to_owned()),
        &env,
    )
    .expect_err("empty list");
    assert!(err.contains("no models returned"), "{err}");
    let err = fetch_models(
        WireApi::Responses,
        &base,
        &Credential::ApiKey("k".to_owned()),
        &env,
    )
    .expect_err("bad json");
    assert!(err.contains("invalid JSON"), "{err}");
    let err = fetch_models(
        WireApi::Completions,
        &base,
        &Credential::ApiKeyEnv("NOPE".to_owned()),
        &env,
    )
    .expect_err("missing env");
    assert!(err.contains("NOPE"), "{err}");
}

#[test]
fn select_models_requires_valid_unique_indices() {
    let list = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
    assert_eq!(
        select_models(&list, "1,3").expect("pick"),
        vec!["a".to_owned(), "c".to_owned()]
    );
    assert_eq!(
        select_models(&list, "3,1,3").expect("dedupe"),
        vec!["c".to_owned(), "a".to_owned()]
    );
    assert!(
        select_models(&list, "")
            .expect_err("empty")
            .contains("at least one")
    );
    assert!(
        select_models(&list, "0")
            .expect_err("zero")
            .contains("out of range")
    );
    assert!(
        select_models(&list, "4")
            .expect_err("high")
            .contains("out of range")
    );
    assert!(
        select_models(&list, "x")
            .expect_err("nan")
            .contains("invalid index")
    );
}

#[test]
fn manual_model_ids_split_and_require_one() {
    assert_eq!(
        parse_model_ids("x1, x2 x3").expect("ids"),
        vec!["x1".to_owned(), "x2".to_owned(), "x3".to_owned()]
    );
    assert_eq!(
        parse_model_ids("x1,x1").expect("dedupe"),
        vec!["x1".to_owned()]
    );
    assert!(
        parse_model_ids(" , ")
            .expect_err("empty")
            .contains("at least one")
    );
}
