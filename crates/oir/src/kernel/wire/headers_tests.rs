//! Session-affinity header assertions across the four wire builders.

use crate::kernel::catalog::{
    Compat, Credential, ModelCaps, ModelSpec, SessionAffinityFormat, WireApi,
};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::wire::{WireKind, WireOptions, build, first_line};

fn spec(kind: WireKind, affinity: bool, format: SessionAffinityFormat) -> ModelSpec {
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
                session_affinity_format: format,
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

fn built_fmt(
    kind: WireKind,
    affinity: bool,
    format: SessionAffinityFormat,
    cache_key: &str,
    retention: CacheRetention,
) -> crate::kernel::wire::WireRequest {
    let opts = WireOptions {
        cache_key: cache_key.to_owned(),
        cache_retention: retention,
        ..WireOptions::default()
    };
    build(kind, &spec(kind, affinity, format), "k", &request(), &opts).expect("builds")
}

fn built(kind: WireKind, affinity: bool, cache_key: &str) -> crate::kernel::wire::WireRequest {
    built_fmt(
        kind,
        affinity,
        SessionAffinityFormat::OpenAi,
        cache_key,
        CacheRetention::Short,
    )
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}

const SID: &str = "s_abc123";
const ALL: [&str; 5] = [
    "session_id",
    "session-id",
    "x-client-request-id",
    "x-session-affinity",
    "x-session-id",
];

fn assert_headers(kind: WireKind, format: SessionAffinityFormat, present: &[&str]) {
    let req = built_fmt(kind, true, format, SID, CacheRetention::Short);
    for name in present {
        assert_eq!(header(&req.headers, name), Some(SID), "{name}");
    }
    for name in ALL {
        if !present.contains(&name) {
            assert_eq!(header(&req.headers, name), None, "absent {name}");
        }
    }
}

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
fn session_headers_completions_formats() {
    use SessionAffinityFormat::{OpenAi, OpenAiNoSession, OpenRouter};
    assert_headers(
        WireKind::Completions,
        OpenAi,
        &["session_id", "x-client-request-id", "x-session-affinity"],
    );
    assert_headers(
        WireKind::Completions,
        OpenAiNoSession,
        &["x-client-request-id", "x-session-affinity"],
    );
    assert_headers(WireKind::Completions, OpenRouter, &["x-session-id"]);
    let off = built_fmt(
        WireKind::Completions,
        false,
        OpenRouter,
        SID,
        CacheRetention::Short,
    );
    for name in ALL {
        assert_eq!(header(&off.headers, name), None, "off {name}");
    }
}

#[test]
fn session_headers_anthropic_on_off_and_empty() {
    use SessionAffinityFormat::OpenRouter;
    let on = built(WireKind::Anthropic, true, SID);
    assert_eq!(header(&on.headers, "x-session-affinity"), Some(SID));
    assert_eq!(header(&on.headers, "session_id"), None);
    assert_headers(WireKind::Anthropic, OpenRouter, &["x-session-id"]);
    for (affinity, key) in [(false, SID), (true, "")] {
        let req = built(WireKind::Anthropic, affinity, key);
        assert_eq!(header(&req.headers, "x-session-affinity"), None);
        assert_eq!(header(&req.headers, "x-session-id"), None);
    }
}

#[test]
fn session_headers_responses_formats_ignore_gate() {
    use SessionAffinityFormat::{OpenAi, OpenAiNoSession, OpenRouter};
    // No boolean gate: the switch off still sends for responses.
    for affinity in [true, false] {
        let req = built_fmt(
            WireKind::Responses,
            affinity,
            OpenAi,
            SID,
            CacheRetention::Short,
        );
        assert_eq!(header(&req.headers, "session-id"), Some(SID));
        assert_eq!(header(&req.headers, "x-client-request-id"), Some(SID));
        assert_eq!(header(&req.headers, "session_id"), None);
        assert_eq!(header(&req.headers, "x-session-affinity"), None);
    }
    assert_headers(
        WireKind::Responses,
        OpenAiNoSession,
        &["x-client-request-id"],
    );
    assert_headers(WireKind::Responses, OpenRouter, &["x-session-id"]);
    let empty = built(WireKind::Responses, true, "");
    for name in ALL {
        assert_eq!(header(&empty.headers, name), None, "empty {name}");
    }
}

#[test]
fn session_headers_gemini_none() {
    for (affinity, key) in [(true, SID), (false, SID), (true, "")] {
        let req = built(WireKind::Gemini, affinity, key);
        for name in ALL {
            assert_eq!(header(&req.headers, name), None, "{name}");
        }
    }
}

#[test]
fn session_header_value_is_full_untruncated() {
    let full = format!("s_{}\nsecond", "a".repeat(80));
    let req = built_fmt(
        WireKind::Completions,
        true,
        SessionAffinityFormat::OpenAi,
        &full,
        CacheRetention::Long,
    );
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
    assert_eq!(body["prompt_cache_retention"], serde_json::json!("24h"));
    // Retention None suppresses headers and both body cache fields.
    let none = built_fmt(
        WireKind::Completions,
        true,
        SessionAffinityFormat::OpenAi,
        &full,
        CacheRetention::None,
    );
    for name in ALL {
        assert_eq!(header(&none.headers, name), None, "none {name}");
    }
    let body: serde_json::Value = serde_json::from_slice(&none.body).expect("json");
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");
}

#[test]
fn anthropic_cache_markers_last_tool_and_plain_string() {
    use crate::kernel::llm::ToolDef;
    let mut req = request();
    req.system = Some(std::sync::Arc::from("sys"));
    req.messages = serde_json::json!([{"role": "user", "content": "hi"}]);
    req.tools = std::sync::Arc::new(vec![
        ToolDef::new("a", "first", serde_json::json!({"type": "object"})),
        ToolDef::new("b", "last", serde_json::json!({"type": "object"})),
    ]);
    let opts = WireOptions {
        cache_retention: CacheRetention::Long,
        cache_key: SID.to_owned(),
        ..WireOptions::default()
    };
    let built = build(
        WireKind::Anthropic,
        &spec(WireKind::Anthropic, true, SessionAffinityFormat::OpenAi),
        "k",
        &req,
        &opts,
    )
    .expect("builds");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json");
    let marker = serde_json::json!({"type": "ephemeral", "ttl": "1h"});
    assert_eq!(body["system"][0]["cache_control"], marker);
    assert!(body.get("cache_control").is_none(), "{body}");
    assert!(body["tools"][0].get("cache_control").is_none());
    assert_eq!(body["tools"][1]["cache_control"], marker);
    assert_eq!(
        body["messages"][0]["content"],
        serde_json::json!([{"type": "text", "text": "hi", "cache_control": marker}])
    );
}
