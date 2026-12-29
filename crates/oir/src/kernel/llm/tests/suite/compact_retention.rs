//! Compaction retention rule (OIR-183 t02 D): condensed compaction
//! forces retention None (no session headers, no prompt_cache_key, no
//! anthropic markers); cached compaction keeps the session retention.

use crate::kernel::catalog::{Compat, Credential, ModelCaps, ModelSpec, WireApi};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::{Request, StreamOptions, ToolDef};
use crate::kernel::wire::{WireOptions, build};

const SESSION: [&str; 5] = [
    "session_id",
    "session-id",
    "x-client-request-id",
    "x-session-affinity",
    "x-session-id",
];

fn spec(wire: WireApi) -> ModelSpec {
    ModelSpec {
        id: "m".to_owned(),
        wire,
        base_url: "https://api.openai.com/v1".to_owned(),
        credential: Credential::ApiKey("k".to_owned()),
        caps: ModelCaps {
            compat: Compat {
                send_session_affinity_headers: true,
                ..Compat::default()
            },
            ..ModelCaps::default()
        },
    }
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
    WireOptions {
        effort: opts.effort.clone(),
        fast: opts.fast,
        cache_retention: opts.cache_retention,
        cache_key: opts.cache_key.clone(),
    }
}

fn request() -> Request {
    Request {
        model: "m".to_owned(),
        system: Some(std::sync::Arc::from("sys")),
        messages: serde_json::json!([
            {"role": "user", "content": [{"type": "text", "text": "hi"}]}
        ]),
        tools: std::sync::Arc::new(vec![ToolDef::new(
            "b",
            "last",
            serde_json::json!({"type": "object"}),
        )]),
        max_tokens: 16,
    }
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
            assert_eq!(
                opts.cache_retention,
                CacheRetention::Long,
                "cached keeps Long"
            );
        }
        // Completions wire from the resulting options.
        let built = build(
            crate::kernel::wire::WireKind::Completions,
            &spec(WireApi::Completions),
            "k",
            &request(),
            &wire_opts(&opts),
        )
        .expect("builds");
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json");
        if condensed {
            assert_eq!(session_headers(&built.headers), [], "{body}");
            assert!(body.get("prompt_cache_key").is_none(), "{body}");
            assert!(body.get("prompt_cache_retention").is_none(), "{body}");
        } else {
            assert_eq!(session_headers(&built.headers).len(), 3, "{body}");
            assert_eq!(
                body["prompt_cache_key"],
                serde_json::json!("sess-compact"),
                "{body}"
            );
            assert_eq!(
                body["prompt_cache_retention"],
                serde_json::json!("24h"),
                "{body}"
            );
        }
        // Anthropic wire from the same compact-mode options.
        let built = build(
            crate::kernel::wire::WireKind::Anthropic,
            &spec(WireApi::Anthropic),
            "k",
            &request(),
            &wire_opts(&opts),
        )
        .expect("builds");
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json");
        if condensed {
            assert_eq!(session_headers(&built.headers), [], "{body}");
            assert!(!body.to_string().contains("cache_control"), "{body}");
            assert_eq!(body["system"], serde_json::json!("sys"), "{body}");
        } else {
            assert_eq!(session_headers(&built.headers).len(), 1, "{body}");
            let marker = serde_json::json!({"type": "ephemeral", "ttl": "1h"});
            assert_eq!(body["system"][0]["cache_control"], marker, "{body}");
            assert_eq!(body["tools"][0]["cache_control"], marker, "{body}");
            assert_eq!(
                body["messages"][0]["content"][0]["cache_control"], marker,
                "{body}"
            );
            assert!(body.get("cache_control").is_none(), "{body}");
        }
    }
    // Short session retention is likewise preserved for cached compaction.
    let base = StreamOptions {
        cache_retention: CacheRetention::Short,
        ..session_opts(WireApi::Completions)
    };
    assert_eq!(
        base.for_compact_mode(false).cache_retention,
        CacheRetention::Short
    );
    assert_eq!(
        base.for_compact_mode(true).cache_retention,
        CacheRetention::None
    );
}
