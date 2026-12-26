//! Session-affinity header assertions across the four wire builders.

use crate::kernel::catalog::{Compat, Credential, ModelCaps, ModelSpec, WireApi};
use crate::kernel::llm::Request;
use crate::kernel::wire::{WireKind, WireOptions, build, first_line};

fn spec(kind: WireKind, affinity: bool) -> ModelSpec {
    let wire = match kind {
        WireKind::Completions => WireApi::Completions,
        WireKind::Anthropic => WireApi::Anthropic,
        WireKind::Responses => WireApi::Responses,
        WireKind::Gemini => WireApi::Gemini,
    };
    ModelSpec {
        id: "m".to_owned(),
        wire,
        base_url: "http://x/v1".to_owned(),
        credential: Credential::ApiKey("k".to_owned()),
        caps: ModelCaps {
            compat: Compat {
                send_session_affinity_headers: affinity,
                ..Compat::default()
            },
            ..ModelCaps::default()
        },
    }
}

fn request() -> Request {
    Request {
        model: "m".to_owned(),
        system: None,
        messages: serde_json::json!([
            {"role": "user", "content": [{"type": "text", "text": "hi"}]}
        ]),
        tools: std::sync::Arc::default(),
        max_tokens: 16,
    }
}

fn built(kind: WireKind, affinity: bool, cache_key: &str) -> crate::kernel::wire::WireRequest {
    let opts = WireOptions {
        cache_key: cache_key.to_owned(),
        ..WireOptions::default()
    };
    build(kind, &spec(kind, affinity), "k", &request(), &opts).expect("builds")
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

const SID: &str = "s_abc123";

#[test]
fn session_headers_completions_on_off_and_empty() {
    let names = ["session_id", "x-client-request-id", "x-session-affinity"];
    let req = built(WireKind::Completions, true, SID);
    for name in names {
        assert_eq!(header(&req.headers, name), Some(SID), "{name}");
    }
    let off = built(WireKind::Completions, false, SID);
    for name in names {
        assert_eq!(header(&off.headers, name), None, "off {name}");
    }
    let empty = built(WireKind::Completions, true, "");
    for name in names {
        assert_eq!(header(&empty.headers, name), None, "empty {name}");
    }
}

#[test]
fn session_headers_anthropic_on_off_and_empty() {
    let on = built(WireKind::Anthropic, true, SID);
    assert_eq!(header(&on.headers, "x-session-affinity"), Some(SID));
    assert_eq!(header(&on.headers, "session_id"), None);
    assert_eq!(header(&on.headers, "x-client-request-id"), None);
    for (affinity, key) in [(false, SID), (true, "")] {
        let req = built(WireKind::Anthropic, affinity, key);
        assert_eq!(header(&req.headers, "x-session-affinity"), None);
    }
}

#[test]
fn session_headers_responses_on_off_and_empty() {
    let on = built(WireKind::Responses, true, SID);
    assert_eq!(header(&on.headers, "session-id"), Some(SID));
    assert_eq!(header(&on.headers, "x-client-request-id"), Some(SID));
    assert_eq!(header(&on.headers, "session_id"), None);
    assert_eq!(header(&on.headers, "x-session-affinity"), None);
    for (affinity, key) in [(false, SID), (true, "")] {
        let req = built(WireKind::Responses, affinity, key);
        assert_eq!(header(&req.headers, "session-id"), None);
        assert_eq!(header(&req.headers, "x-client-request-id"), None);
    }
}

#[test]
fn session_headers_gemini_none() {
    for (affinity, key) in [(true, SID), (false, SID), (true, "")] {
        let req = built(WireKind::Gemini, affinity, key);
        for name in [
            "session_id",
            "session-id",
            "x-client-request-id",
            "x-session-affinity",
        ] {
            assert_eq!(header(&req.headers, name), None, "{name}");
        }
    }
}

#[test]
fn session_header_value_is_full_untruncated() {
    let full = format!("s_{}\nsecond", "a".repeat(80));
    let req = built(WireKind::Completions, true, &full);
    assert_eq!(
        header(&req.headers, "x-session-affinity"),
        Some(full.as_str())
    );
    assert_eq!(header(&req.headers, "session_id"), Some(full.as_str()));
    let body: serde_json::Value = serde_json::from_slice(&req.body).expect("json");
    assert_eq!(
        body["prompt_cache_key"],
        serde_json::json!(first_line(&full, 64))
    );
}
