use crate::kernel::catalog::{
    Compat, ModelSpec, PromptCacheKeyMode, SessionAffinityFormat, WireApi,
};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::{Request, ToolDef};
use crate::kernel::wire::tests::ALL_SESSION_HEADERS as ALL_SESSION;
use crate::kernel::wire::{WireKind, WireOptions, build};
use serde_json::json;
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
    let openai = "https://api.openai.com/v1";
    let base = if case.openai_host {
        openai
    } else {
        "http://127.0.0.1:9/v1"
    };
    let mut spec = crate::kernel::mcp::tests::fixtures::model_spec("m", wire, base, "k");
    spec.caps.compat = Compat {
        send_session_affinity_headers: case.gate,
        session_affinity_format: case.format,
        prompt_cache_key_mode: case.mode,
        supports_long_cache_retention: case.supports_long,
        ..Compat::default()
    };
    spec
}
fn request() -> Request {
    let schema = json!({"type": "object"});
    Request {
        model: "m".to_owned(),
        system: Some(std::sync::Arc::from("sys")),
        messages: json!([
            {"role": "user", "content": [{"type": "text", "text": "first"}]},
            {"role": "assistant", "content": [{"type": "text", "text": "middle"}]},
            {"role": "user", "content": [{"type": "text", "text": "hi"}]}
        ]),
        tools: std::sync::Arc::new(vec![
            ToolDef::new("a", "first", schema.clone()),
            ToolDef::new("b", "last", schema),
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
            let auto = case.mode == PromptCacheKeyMode::Auto;
            let on_openai = case.openai_host || long24(case);
            case.mode == PromptCacheKeyMode::Enabled || (auto && on_openai)
        }
        WireKind::Responses => case.mode != PromptCacheKeyMode::Disabled,
        WireKind::Anthropic | WireKind::Gemini => false,
    }
}
fn want_cache_key(sid: &str) -> String {
    if sid.len() > 64 {
        format!("s_{}", "a".repeat(62))
    } else {
        sid.split('\n').next().unwrap_or("").to_owned()
    }
}
fn check_with(case: &Case, req: &Request) {
    let ctx = format!("{case:?}");
    let opts = WireOptions {
        cache_retention: case.retention,
        cache_key: case.sid.clone(),
        ..WireOptions::default()
    };
    let built = build(case.kind, &spec(case), "k", req, &opts).expect("builds");
    let entries = |names: &[&str]| -> Vec<(String, String)> {
        names
            .iter()
            .map(|n| ((*n).to_owned(), case.sid.clone()))
            .collect()
    };
    let got: Vec<(String, String)> = built
        .headers
        .iter()
        .filter(|(n, _)| ALL_SESSION.contains(&n.as_str()))
        .cloned()
        .collect();
    assert_eq!(got, entries(&expected_names(case)), "{ctx}");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json body");
    if expected_key(case) {
        let key = json!(want_cache_key(&case.sid));
        assert_eq!(body["prompt_cache_key"], key, "{ctx}: {body}");
    } else {
        assert!(body.get("prompt_cache_key").is_none(), "{ctx}: {body}");
    }
    let retention = matches!(case.kind, WireKind::Completions | WireKind::Responses);
    if retention && long24(case) {
        assert_eq!(body["prompt_cache_retention"], json!("24h"), "{ctx}");
    } else {
        let none = body.get("prompt_cache_retention").is_none();
        assert!(none, "{ctx}: {body}");
    }
    if case.kind == WireKind::Anthropic {
        assert!(body.get("cache_control").is_none(), "{ctx}: {body}");
        if case.retention == CacheRetention::None {
            assert_eq!(body["system"], json!("sys"), "{ctx}");
            let plain = !body.to_string().contains("cache_control");
            assert!(plain, "{ctx}: {body}");
        } else {
            let mut marker = json!({"type": "ephemeral"});
            if long24(case) {
                marker["ttl"] = json!("1h");
            }
            assert_eq!(body["system"][0]["cache_control"], marker, "{ctx}: {body}");
            let tools = body["tools"].as_array().expect("tools");
            assert!(tools[0].get("cache_control").is_none(), "{ctx}: {body}");
            assert_eq!(tools[1]["cache_control"], marker, "{ctx}: {body}");
            let messages = body["messages"].as_array().expect("messages");
            let last = messages.last().expect("msg");
            if last["role"] == "assistant" {
                let clean = !body["messages"].to_string().contains("cache_control");
                assert!(clean, "{ctx}: assistant-last unmarked: {body}");
            } else {
                let blocks = last["content"].as_array().expect("blocks");
                let n = blocks.len();
                assert_eq!(blocks[n - 1]["cache_control"], marker, "{ctx}: {body}");
                for earlier in &messages[..messages.len() - 1] {
                    let clean = !earlier.to_string().contains("cache_control");
                    assert!(clean, "{ctx}: only the last message is marked: {body}");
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
    let sids = [String::new(), long_sid, "sess\nsecond-line".to_owned()];
    let req = request();
    let mut n = 0usize;
    let kinds = [
        WireKind::Completions,
        WireKind::Responses,
        WireKind::Anthropic,
        WireKind::Gemini,
    ];
    for kind in kinds {
        for format in [OpenAi, OpenAiNoSession, OpenRouter] {
            for mode in [Auto, Enabled, Disabled] {
                let retentions = [
                    CacheRetention::Short,
                    CacheRetention::Long,
                    CacheRetention::None,
                ];
                for retention in retentions {
                    for supports_long in [true, false] {
                        for openai_host in [false, true] {
                            for gate in [true, false] {
                                for sid in sids.clone() {
                                    let c = Case {
                                        kind,
                                        format,
                                        mode,
                                        retention,
                                        supports_long,
                                        openai_host,
                                        gate,
                                        sid,
                                    };
                                    check_with(&c, &req);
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
    req.messages[2]["role"] = json!("assistant");
    check_with(&case, &req);
}
