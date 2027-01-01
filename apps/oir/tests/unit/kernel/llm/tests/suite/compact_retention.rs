//! Compaction retention rule (OIR-183 t02 D): condensed compaction
//! forces retention None (no session headers, no prompt_cache_key, no
//! anthropic markers); cached compaction keeps the session retention.
use crate::kernel::catalog::{Compat, ModelCaps, ModelSpec, WireApi};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::{Request, StreamOptions, ToolDef};
use crate::kernel::mcp::tests::fixtures::{model_spec_caps, wire_options};
use crate::kernel::wire::{WireOptions, build};
const SESSION: [&str; 5] = [
    "session_id",
    "session-id",
    "x-client-request-id",
    "x-session-affinity",
    "x-session-id",
];
fn spec(wire: WireApi) -> ModelSpec {
    model_spec_caps(
        "m",
        wire,
        "https://api.openai.com/v1",
        "k",
        ModelCaps {
            compat: Compat {
                send_session_affinity_headers: true,
                ..Compat::default()
            },
            ..ModelCaps::default()
        },
    )
}
fn session_opts(wire: WireApi) -> StreamOptions {
    StreamOptions {
        spec: Some(spec(wire)),
        cache_retention: CacheRetention::Long,
        cache_key: "sess-compact".to_owned(),
        ..StreamOptions::default()
    }
}
fn wire_opts(opts: &StreamOptions) -> WireOptions {
    // Same translation as llm::attempt::Resolved::new.
    wire_options(
        &opts.effort,
        opts.fast,
        opts.cache_retention,
        &opts.cache_key,
    )
}
fn request() -> Request {
    Request {
        model: "m".to_owned(),
        system: Some(std::sync::Arc::from("sys")),
        messages: serde_json::json!([{"role":"user","content":[{"type":"text","text":"hi"}]}]),
        tools: std::sync::Arc::new(vec![ToolDef::new(
            "b",
            "last",
            serde_json::json!({"type": "object"}),
        )]),
        max_tokens: 16,
    }
}
fn build_body(wire: WireApi, opts: &StreamOptions) -> (Vec<(String, String)>, serde_json::Value) {
    let kind = match wire {
        WireApi::Completions => crate::kernel::wire::WireKind::Completions,
        WireApi::Anthropic => crate::kernel::wire::WireKind::Anthropic,
        _ => unreachable!("only completions/anthropic exercised"),
    };
    let built = build(kind, &spec(wire), "k", &request(), &wire_opts(opts)).expect("builds");
    let body = serde_json::from_slice(&built.body).expect("json");
    (built.headers, body)
}
fn session_headers(headers: &[(String, String)]) -> Vec<(String, String)> {
    headers
        .iter()
        .filter(|(n, _)| SESSION.contains(&n.as_str()))
        .cloned()
        .collect()
}
#[test]
fn condensed_compaction_forces_retention_none_cached_keeps_it() {
    for condensed in [true, false] {
        let base = session_opts(WireApi::Completions);
        let opts = base.for_compact_mode(condensed);
        assert_eq!(opts.cache_key, base.cache_key, "cache_key preserved");
        if condensed {
            assert_eq!(opts.cache_retention, CacheRetention::None);
        } else {
            let __m = "cached keeps Long";
            assert_eq!(opts.cache_retention, CacheRetention::Long, "{__m}");
        }
        // Completions wire from the resulting options.
        let (headers, body) = build_body(WireApi::Completions, &opts);
        if condensed {
            assert_eq!(session_headers(&headers), [], "{body}");
            assert!(body.get("prompt_cache_key").is_none(), "{body}");
            assert!(body.get("prompt_cache_retention").is_none(), "{body}");
        } else {
            assert_eq!(session_headers(&headers).len(), 3, "{body}");
            let __a = &body["prompt_cache_key"];
            let __b = &serde_json::json!("sess-compact");
            assert_eq!(__a, __b, "{body}");
            let __a = &body["prompt_cache_retention"];
            let __b = &serde_json::json!("24h");
            assert_eq!(__a, __b, "{body}");
        }
        // Anthropic wire from the same compact-mode options.
        let (headers, body) = build_body(WireApi::Anthropic, &opts);
        if condensed {
            assert_eq!(session_headers(&headers), [], "{body}");
            assert!(!body.to_string().contains("cache_control"), "{body}");
            assert_eq!(body["system"], serde_json::json!("sys"), "{body}");
        } else {
            assert_eq!(session_headers(&headers).len(), 1, "{body}");
            let marker = serde_json::json!({"type": "ephemeral", "ttl": "1h"});
            assert_eq!(body["system"][0]["cache_control"], marker, "{body}");
            assert_eq!(body["tools"][0]["cache_control"], marker, "{body}");
            let __a = &body["messages"][0]["content"][0]["cache_control"];
            let __b = &marker;
            assert_eq!(__a, __b, "{body}");
            assert!(body.get("cache_control").is_none(), "{body}");
        }
    }
    // Short session retention is likewise preserved for cached compaction.
    let base = StreamOptions {
        cache_retention: CacheRetention::Short,
        ..session_opts(WireApi::Completions)
    };
    let __a = &base.for_compact_mode(false).cache_retention;
    let __b = &CacheRetention::Short;
    assert_eq!(__a, __b);
    let __a = &base.for_compact_mode(true).cache_retention;
    let __b = &CacheRetention::None;
    assert_eq!(__a, __b);
}
