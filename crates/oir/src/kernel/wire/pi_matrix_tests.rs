//! Pi comparison matrix: completions / responses / anthropic x
//! sessionAffinityFormat x promptCacheKeyMode x retention x
//! supportsLongCacheRetention x base_url host x gate x sid.
//! Expected values are the pi table from the brief, computed
//! independently of the builders under test.

use crate::kernel::catalog::{
    Compat, Credential, ModelCaps, ModelSpec, PromptCacheKeyMode, SessionAffinityFormat, WireApi,
};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::{Request, ToolDef};
use crate::kernel::wire::{WireKind, WireOptions, build};

const ALL_SESSION: [&str; 5] = [
    "session_id",
    "session-id",
    "x-client-request-id",
    "x-session-affinity",
    "x-session-id",
];

#[derive(Debug, Clone)]
struct Case {
    kind: WireKind,
    format: SessionAffinityFormat,
    mode: PromptCacheKeyMode,
    retention: CacheRetention,
    supports_long: bool,
    openai_host: bool,
    gate: bool,
    sid: String,
}

fn spec(case: &Case) -> ModelSpec {
    let wire = match case.kind {
        WireKind::Completions => WireApi::Completions,
        WireKind::Responses => WireApi::Responses,
        WireKind::Anthropic => WireApi::Anthropic,
        WireKind::Gemini => WireApi::Gemini,
    };
    ModelSpec {
        id: "m".to_owned(),
        wire,
        base_url: if case.openai_host {
            "https://api.openai.com/v1".to_owned()
        } else {
            "http://127.0.0.1:9/v1".to_owned()
        },
        credential: Credential::ApiKey("k".to_owned()),
        caps: ModelCaps {
            compat: Compat {
                send_session_affinity_headers: case.gate,
                session_affinity_format: case.format,
                prompt_cache_key_mode: case.mode,
                supports_long_cache_retention: case.supports_long,
                ..Compat::default()
            },
            ..ModelCaps::default()
        },
    }
}

fn request() -> Request {
    Request {
        model: "m".to_owned(),
        system: Some(std::sync::Arc::from("sys")),
        messages: serde_json::json!([
            {"role": "user", "content": [{"type": "text", "text": "first"}]},
            {"role": "assistant", "content": [{"type": "text", "text": "middle"}]},
            {"role": "user", "content": [{"type": "text", "text": "hi"}]}
        ]),
        tools: std::sync::Arc::new(vec![
            ToolDef::new("a", "first", serde_json::json!({"type": "object"})),
            ToolDef::new("b", "last", serde_json::json!({"type": "object"})),
        ]),
        max_tokens: 16,
    }
}

fn expected_names(case: &Case) -> Vec<&'static str> {
    use SessionAffinityFormat::{OpenAi, OpenAiNoSession, OpenRouter};
    if case.sid.is_empty() || case.retention == CacheRetention::None {
        return Vec::new();
    }
    let names: &[&str] = match case.kind {
        WireKind::Completions => {
            if !case.gate {
                return Vec::new();
            }
            match case.format {
                OpenRouter => &["x-session-id"],
                OpenAiNoSession => &["x-client-request-id", "x-session-affinity"],
                OpenAi => &["session_id", "x-client-request-id", "x-session-affinity"],
            }
        }
        WireKind::Responses => match case.format {
            OpenRouter => &["x-session-id"],
            OpenAiNoSession => &["x-client-request-id"],
            OpenAi => &["session-id", "x-client-request-id"],
        },
        WireKind::Anthropic => {
            if !case.gate {
                return Vec::new();
            }
            if case.format == OpenRouter {
                &["x-session-id"]
            } else {
                &["x-session-affinity"]
            }
        }
        WireKind::Gemini => &[],
    };
    names.to_vec()
}

fn long24(case: &Case) -> bool {
    case.retention == CacheRetention::Long && case.supports_long
}

fn expected_key(case: &Case) -> bool {
    if case.retention == CacheRetention::None || case.sid.is_empty() {
        return false;
    }
    match case.kind {
        WireKind::Completions => {
            case.mode == PromptCacheKeyMode::Enabled
                || (case.mode == PromptCacheKeyMode::Auto && (case.openai_host || long24(case)))
        }
        WireKind::Responses => case.mode != PromptCacheKeyMode::Disabled,
        WireKind::Anthropic | WireKind::Gemini => false,
    }
}

/// Literal oracle (not the production first_line): a sid longer than
/// 64 chars truncates to "s_" + 62 "a"s; a short sid keeps only its
/// first line (newline before the cut).
fn want_cache_key(sid: &str) -> String {
    if sid.len() > 64 {
        format!("s_{}", "a".repeat(62))
    } else {
        sid.split('\n').next().unwrap_or("").to_owned()
    }
}

fn check(case: &Case) {
    check_with(case, &request());
}

fn check_with(case: &Case, req: &Request) {
    let ctx = format!("{case:?}");
    let opts = WireOptions {
        cache_retention: case.retention,
        cache_key: case.sid.clone(),
        ..WireOptions::default()
    };
    let built = build(case.kind, &spec(case), "k", req, &opts).expect("builds");
    let want: Vec<(String, String)> = expected_names(case)
        .iter()
        .map(|n| ((*n).to_owned(), case.sid.clone()))
        .collect();
    let got: Vec<(String, String)> = built
        .headers
        .iter()
        .filter(|(n, _)| ALL_SESSION.contains(&n.as_str()))
        .cloned()
        .collect();
    assert_eq!(got, want, "{ctx}");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json body");
    if expected_key(case) {
        assert_eq!(
            body["prompt_cache_key"],
            serde_json::json!(want_cache_key(&case.sid)),
            "{ctx}: {body}"
        );
    } else {
        assert!(body.get("prompt_cache_key").is_none(), "{ctx}: {body}");
    }
    let want_retention =
        matches!(case.kind, WireKind::Completions | WireKind::Responses) && long24(case);
    if want_retention {
        assert_eq!(
            body["prompt_cache_retention"],
            serde_json::json!("24h"),
            "{ctx}"
        );
    } else {
        assert!(
            body.get("prompt_cache_retention").is_none(),
            "{ctx}: {body}"
        );
    }
    if case.kind == WireKind::Anthropic {
        assert!(body.get("cache_control").is_none(), "{ctx}: {body}");
        if case.retention == CacheRetention::None {
            assert_eq!(body["system"], serde_json::json!("sys"), "{ctx}");
            assert!(!body.to_string().contains("cache_control"), "{ctx}: {body}");
        } else {
            let mut marker = serde_json::json!({"type": "ephemeral"});
            if long24(case) {
                marker["ttl"] = serde_json::json!("1h");
            }
            assert_eq!(body["system"][0]["cache_control"], marker, "{ctx}: {body}");
            let tools = body["tools"].as_array().expect("tools");
            assert!(tools[0].get("cache_control").is_none(), "{ctx}: {body}");
            assert_eq!(tools[1]["cache_control"], marker, "{ctx}: {body}");
            let messages = body["messages"].as_array().expect("messages");
            let last = messages.last().expect("msg");
            if last["role"] == "assistant" {
                assert!(
                    !body["messages"].to_string().contains("cache_control"),
                    "{ctx}: assistant-last message is unmarked: {body}"
                );
            } else {
                assert_eq!(
                    last["content"][last["content"].as_array().expect("blocks").len() - 1]["cache_control"],
                    marker,
                    "{ctx}: {body}"
                );
                for earlier in &messages[..messages.len() - 1] {
                    assert!(
                        !earlier.to_string().contains("cache_control"),
                        "{ctx}: only the last message is marked: {body}"
                    );
                }
            }
        }
    }
}

#[test]
fn pi_comparison_matrix() {
    use PromptCacheKeyMode::{Auto, Disabled, Enabled};
    use SessionAffinityFormat::{OpenAi, OpenAiNoSession, OpenRouter};
    let long_sid = format!("s_{}\nsecond-line", "a".repeat(80));
    let mut n = 0usize;
    for kind in [
        WireKind::Completions,
        WireKind::Responses,
        WireKind::Anthropic,
        WireKind::Gemini,
    ] {
        for format in [OpenAi, OpenAiNoSession, OpenRouter] {
            for mode in [Auto, Enabled, Disabled] {
                for retention in [
                    CacheRetention::Short,
                    CacheRetention::Long,
                    CacheRetention::None,
                ] {
                    for supports_long in [true, false] {
                        for openai_host in [false, true] {
                            for gate in [true, false] {
                                for sid in [
                                    String::new(),
                                    long_sid.clone(),
                                    "sess\nsecond-line".to_owned(),
                                ] {
                                    check(&Case {
                                        kind,
                                        format,
                                        mode,
                                        retention,
                                        supports_long,
                                        openai_host,
                                        gate,
                                        sid,
                                    });
                                    n += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert_eq!(n, 4 * 3 * 3 * 3 * 2 * 2 * 2 * 3);
}

#[test]
fn pi_anthropic_assistant_last_message_unmarked() {
    let case = Case {
        kind: WireKind::Anthropic,
        format: SessionAffinityFormat::OpenAi,
        mode: PromptCacheKeyMode::Auto,
        retention: CacheRetention::Long,
        supports_long: true,
        openai_host: false,
        gate: true,
        sid: "s_x".to_owned(),
    };
    let mut req = request();
    req.messages[2]["role"] = serde_json::json!("assistant");
    check_with(&case, &req);
}
