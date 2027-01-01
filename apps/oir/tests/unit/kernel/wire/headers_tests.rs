use crate::kernel::catalog::{Compat, ModelSpec, SessionAffinityFormat, WireApi};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::{Request, ToolDef};
use crate::kernel::mcp::tests::fixtures::{model_spec, request as fixture_request};
use crate::kernel::wire::tests::ALL_SESSION_HEADERS as ALL;
use crate::kernel::wire::{WireKind, WireOptions, WireRequest, build, first_line};
use SessionAffinityFormat::{OpenAi as A, OpenAiNoSession as N, OpenRouter as R};
use WireKind::{Anthropic as An, Completions as Co, Gemini as Ge, Responses as Re};
const SID: &str = "s_abc123";
fn spec(kind: WireKind, affinity: bool, format: SessionAffinityFormat) -> ModelSpec {
    let wire = match kind {
        Co => WireApi::Completions,
        An => WireApi::Anthropic,
        Re => WireApi::Responses,
        Ge => WireApi::Gemini,
    };
    let mut spec = model_spec("m", wire, "http://x/v1", "k");
    spec.caps.compat = Compat {
        send_session_affinity_headers: affinity,
        session_affinity_format: format,
        ..Compat::default()
    };
    spec
}
fn request() -> Request {
    fixture_request(
        "m",
        None,
        serde_json::json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
        16,
    )
}
fn built_fmt(
    kind: WireKind,
    affinity: bool,
    format: SessionAffinityFormat,
    cache_key: &str,
    retention: CacheRetention,
) -> WireRequest {
    let opts = WireOptions {
        cache_key: cache_key.to_owned(),
        cache_retention: retention,
        ..WireOptions::default()
    };
    build(kind, &spec(kind, affinity, format), "k", &request(), &opts).expect("builds")
}
fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.as_str())
}
fn wanted(codes: &str) -> Vec<&'static str> {
    codes
        .split_whitespace()
        .map(|code| match code {
            "sid" => "session_id",
            "id" => "session-id",
            "cid" => "x-client-request-id",
            "aff" => "x-session-affinity",
            "xsid" => "x-session-id",
            _ => panic!("unknown header code {code}"),
        })
        .collect()
}
#[test]
fn session_affinity_headers_matrix() {
    let rows: &[(&str, WireKind, bool, SessionAffinityFormat, &str, &str)] = &[
        ("completions on", Co, true, A, SID, "sid cid aff"),
        ("completions off", Co, false, A, SID, ""),
        ("completions empty key", Co, true, A, "", ""),
        ("completions no-session", Co, true, N, SID, "cid aff"),
        ("completions openrouter", Co, true, R, SID, "xsid"),
        ("completions openrouter off", Co, false, R, SID, ""),
        ("anthropic openai", An, true, A, SID, "aff"),
        ("anthropic openrouter", An, true, R, SID, "xsid"),
        ("anthropic off", An, false, A, SID, ""),
        ("anthropic empty key", An, true, A, "", ""),
        ("responses openai on", Re, true, A, SID, "id cid"),
        ("responses openai off", Re, false, A, SID, "id cid"),
        ("responses no-session", Re, true, N, SID, "cid"),
        ("responses openrouter", Re, true, R, SID, "xsid"),
        ("responses empty key", Re, true, A, "", ""),
        ("gemini on", Ge, true, A, SID, ""),
        ("gemini off", Ge, false, A, SID, ""),
        ("gemini empty key", Ge, true, A, "", ""),
    ];
    for (case, kind, gate, format, key, codes) in rows {
        let req = built_fmt(*kind, *gate, *format, key, CacheRetention::Short);
        let present = wanted(codes);
        for name in ALL {
            let want = present.contains(&name).then_some(SID);
            assert_eq!(header(&req.headers, name), want, "{case}: {name}");
        }
    }
    let full = format!("s_{}\nsecond", "a".repeat(80));
    let req = built_fmt(Co, true, A, &full, CacheRetention::Long);
    let aff = header(&req.headers, "x-session-affinity");
    assert_eq!(aff, Some(full.as_str()));
    assert_eq!(header(&req.headers, "session_id"), Some(full.as_str()));
    let body: serde_json::Value = serde_json::from_slice(&req.body).expect("json");
    let key = serde_json::json!(first_line(&full, 64));
    assert_eq!(body["prompt_cache_key"], key);
    assert_eq!(body["prompt_cache_retention"], serde_json::json!("24h"));
    let none = built_fmt(Co, true, A, &full, CacheRetention::None);
    for name in ALL {
        assert_eq!(header(&none.headers, name), None, "none {name}");
    }
    let body: serde_json::Value = serde_json::from_slice(&none.body).expect("json");
    assert!(body.get("prompt_cache_key").is_none(), "{body}");
    assert!(body.get("prompt_cache_retention").is_none(), "{body}");
    let mut req = request();
    req.system = Some(std::sync::Arc::from("sys"));
    req.messages = serde_json::json!([{"role": "user", "content": "hi"}]);
    let obj = serde_json::json!({"type": "object"});
    req.tools = std::sync::Arc::new(vec![
        ToolDef::new("a", "first", obj.clone()),
        ToolDef::new("b", "last", obj),
    ]);
    let opts = WireOptions {
        cache_retention: CacheRetention::Long,
        cache_key: SID.to_owned(),
        ..WireOptions::default()
    };
    let built = build(An, &spec(An, true, A), "k", &req, &opts).expect("builds");
    let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json");
    let marker = serde_json::json!({"type": "ephemeral", "ttl": "1h"});
    assert_eq!(body["system"][0]["cache_control"], marker);
    assert!(body.get("cache_control").is_none(), "{body}");
    assert!(body["tools"][0].get("cache_control").is_none());
    assert_eq!(body["tools"][1]["cache_control"], marker);
    let want = serde_json::json!([{"type": "text", "text": "hi", "cache_control": marker}]);
    assert_eq!(body["messages"][0]["content"], want);
}
