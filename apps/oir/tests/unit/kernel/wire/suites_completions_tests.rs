use super::suites::*;
const FIXTURE: &str = concat!(
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{\"role\":\"assistant\",\"content\":\"\",\"reasoning_content\":\"User\"},\"finish_reason\":null}],\"usage\":null}\n\n",
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{\"reasoning_content\":\" wants Paris weather.\",\"content\":\"I'll check the weather for Paris now.\\n\\n\"},\"finish_reason\":null}],\"usage\":null}\n\n",
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_paris\",\"type\":\"function\",\"function\":{\"name\":\"get_weather\",\"arguments\":\"\"}}]},\"finish_reason\":null}],\"usage\":null}\n\n",
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"{\\\"ci\"}}]},\"finish_reason\":null}],\"usage\":null}\n\n",
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"ty\\\"\"}}]},\"finish_reason\":null}],\"usage\":null}\n\n",
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\": \\\"Paris\\\"}\"}}]},\"finish_reason\":null}],\"usage\":null}\n\n",
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[{\"delta\":{},\"finish_reason\":\"tool_calls\"}],\"usage\":null}\n\n",
    "data: {\"id\":\"chatcmpl-m0\",\"model\":\"group/flash\",\"choices\":[],\"usage\":{\"prompt_tokens\":123,\"completion_tokens\":45,\"total_tokens\":168}}\n\n",
    "data: [DONE]\n\n",
);
#[test]
fn wire_completions_sse_parse() {
    let mut parser = SseParser::new();
    let mut completions = CompletionsParser::new();
    let mut deltas = Vec::new();
    parser.feed(FIXTURE.as_bytes(), |ev| {
        deltas.extend(completions.handle(&ev).expect("event parses"));
    });
    parser.finish(|ev| {
        deltas.extend(completions.handle(&ev).expect("event parses"));
    });
    let result = completions.finish().expect("finish");
    assert_eq!(result.text, "I'll check the weather for Paris now.\n\n");
    assert_eq!(result.thinking, "User wants Paris weather.");
    let call = &result.tool_calls[0];
    assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
    assert_eq!(call.id, "call_paris");
    assert_eq!(call.name, "get_weather");
    assert_eq!(call.arguments, "{\"city\": \"Paris\"}");
    assert_eq!(call.args(), Some(json!({"city": "Paris"})));
    assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
    assert_eq!(result.usage.input_tokens, 123);
    assert_eq!(result.usage.output_tokens, 45);
    assert_eq!(result.usage.total_tokens(), 168);
    assert!(!result.cutoff, "[DONE] seen");
    assert_eq!(delta_text(&deltas), result.text);
    let tool_names: Vec<&str> = deltas
        .iter()
        .filter_map(|d| match d {
            StreamDelta::ToolCall { name, .. } if !name.is_empty() => Some(name.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(tool_names, vec!["get_weather"]);
}
#[test]
fn config_bind_wire_completions_fields() {
    let acme = acme();
    let req = hi_request("group/flash", 128);
    let mut tiered = acme.clone();
    tiered.caps = ModelCaps {
        reasoning: true,
        fast: FastMode::ServiceTier,
        fast_tier: "priority".to_owned(),
        ..ModelCaps::default()
    };
    let opts = wire_options("low", true, CacheRetention::Long, "sess-1\nsecond");
    let b = body(WireKind::Completions, &tiered, &req, &opts);
    veq(&b["reasoning_effort"], &json!("low"), "effort");
    veq(&b["service_tier"], &json!("priority"), "tier");
    veq(&b["prompt_cache_key"], &json!("sess-1"), "long key");
    veq(&b["prompt_cache_retention"], &json!("24h"), "24h retention");
    let five = WireOptions {
        cache_retention: CacheRetention::Short,
        ..opts.clone()
    };
    let b = body(WireKind::Completions, &tiered, &req, &five);
    assert!(b.get("prompt_cache_key").is_none());
    assert!(b.get("prompt_cache_retention").is_none());
    let mut enabled = tiered.clone();
    enabled.caps.compat.prompt_cache_key_mode = PromptCacheKeyMode::Enabled;
    let b = body(WireKind::Completions, &enabled, &req, &five);
    veq(&b["prompt_cache_key"], &json!("sess-1"), "enabled key");
    assert!(b.get("prompt_cache_retention").is_none());
    let mut disabled = tiered.clone();
    disabled.caps.compat.prompt_cache_key_mode = PromptCacheKeyMode::Disabled;
    let b = body(WireKind::Completions, &disabled, &req, &opts);
    assert!(b.get("prompt_cache_key").is_none());
    let __a0 = &b["prompt_cache_retention"];
    veq(__a0, &json!("24h"), "retention kept");
    let mut openai = tiered.clone();
    openai.base_url = OPENAI_URL.to_owned();
    let b = body(WireKind::Completions, &openai, &req, &five);
    veq(&b["prompt_cache_key"], &json!("sess-1"), "openai short key");
    let mut no_long = tiered.clone();
    no_long.caps.compat.supports_long_cache_retention = false;
    let b = body(WireKind::Completions, &no_long, &req, &opts);
    assert!(b.get("prompt_cache_key").is_none());
    assert!(b.get("prompt_cache_retention").is_none());
    let off = WireOptions {
        fast: true,
        cache_retention: CacheRetention::None,
        ..opts.clone()
    };
    let b = body(WireKind::Completions, &acme, &req, &off);
    assert!(b.get("prompt_cache_key").is_none());
    assert!(b.get("prompt_cache_retention").is_none());
    let __a = b.get("service_tier").is_none();
    assert!(__a, "acme must not send service_tier: {b}");
    veq(&b["reasoning_effort"], &json!("low"), "off effort");
    let mut muted = acme;
    muted.caps = ModelCaps::default();
    let b = body(WireKind::Completions, &muted, &req, &opts);
    assert!(b.get("reasoning_effort").is_none());
    assert!(b.get("service_tier").is_none());
    veq(&b["prompt_cache_key"], &json!("sess-1"), "muted key");
}
#[test]
fn config_bind_wire_compat_completions() {
    let req = hi_request("group/flash", 512);
    let body_of = |compat: Compat| {
        let mut spec = completions_spec();
        spec.caps.reasoning = true;
        spec.caps.compat = compat;
        let opts = WireOptions {
            effort: "low".to_owned(),
            ..WireOptions::default()
        };
        body(WireKind::Completions, &spec, &req, &opts)
    };
    let b = body_of(Compat::default());
    veq(&b["max_tokens"], &json!(512), "max_tokens");
    assert!(b.get("max_completion_tokens").is_none());
    veq(&b["messages"][0]["role"], &json!("system"), "system role");
    veq(&b["reasoning_effort"], &json!("low"), "effort");
    veq(&b["stream_options"]["include_usage"], &json!(true), "usage");
    let flipped = Compat {
        max_tokens_field: MaxTokensField::MaxCompletionTokens,
        supports_developer_role: true,
        supports_reasoning_effort: false,
        supports_usage_in_streaming: false,
        supports_strict_mode: false,
        send_session_affinity_headers: false,
        ..Compat::default()
    };
    let b = body_of(flipped);
    veq(&b["max_completion_tokens"], &json!(512), "max_completion");
    assert!(b.get("max_tokens").is_none(), "{b}");
    veq(&b["messages"][0]["role"], &json!("developer"), "dev role");
    assert!(b.get("reasoning_effort").is_none(), "{b}");
    assert!(b.get("stream_options").is_none(), "{b}");
}
#[test]
fn wire_completions_build_request_shape() {
    let spec = acme();
    let schema = json!({"type": "object"});
    let mut req = hi_request("group/flash", 256);
    req.messages = json!([
        {"role": "user", "content": [{"type": "text", "text": "hi"}]},
        {"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "get_weather", "input": {"city": "Paris"}}]},
    ]);
    req.tools = std::sync::Arc::new(vec![ToolDef::new("get_weather", "weather", schema)]);
    let __a0 = WireKind::Completions;
    let out = build(__a0, &spec, "k", &req, &WireOptions::default()).expect("builds");
    assert_eq!(out.url, format!("{GW_URL}/chat/completions"));
    assert!(
        out.headers
            .contains(&("authorization".to_owned(), "Bearer k".to_owned())),
        "{:?}",
        out.headers
    );
    let b: Value = serde_json::from_slice(&out.body).expect("json");
    veq(&b["stream"], &json!(true), "stream");
    veq(&b["stream_options"]["include_usage"], &json!(true), "usage");
    veq(&b["messages"][0]["role"], &json!("system"), "system role");
    let name = &b["messages"][2]["tool_calls"][0]["function"]["name"];
    veq(name, &json!("get_weather"), "tool call name");
    veq(&b["tools"][0]["type"], &json!("function"), "tool type");
}
