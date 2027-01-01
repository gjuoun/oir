use super::suites::*;
#[test]
fn config_bind_wire_responses_fields() {
    let caps = ModelCaps {
        reasoning: true,
        fast: FastMode::ServiceTier,
        fast_tier: "priority".to_owned(),
        ..ModelCaps::default()
    };
    let gpt = model_spec_caps("gpt-5", WireApi::Responses, OPENAI_URL, "k", caps);
    let req = hi_request("gpt-5", 128);
    let opts = wire_options("low", true, CacheRetention::Long, "sess\nsecond");
    let b = body(WireKind::Responses, &gpt, &req, &opts);
    veq(&b["reasoning"], &json!({"effort": "low"}), "low effort");
    veq(&b["service_tier"], &json!("priority"), "fast tier");
    veq(&b["prompt_cache_key"], &json!("sess"), "long key");
    veq(&b["prompt_cache_retention"], &json!("24h"), "24h retention");
    let five = WireOptions {
        cache_retention: CacheRetention::Short,
        ..opts.clone()
    };
    let b = body(WireKind::Responses, &gpt, &req, &five);
    veq(&b["prompt_cache_key"], &json!("sess"), "short key");
    assert!(b.get("prompt_cache_retention").is_none());
    let off = WireOptions {
        fast: false,
        cache_retention: CacheRetention::None,
        ..opts.clone()
    };
    let b = body(WireKind::Responses, &gpt, &req, &off);
    assert!(b.get("prompt_cache_key").is_none());
    assert!(b.get("prompt_cache_retention").is_none());
    assert!(b.get("service_tier").is_none());
    let __a0 = &b["reasoning"];
    veq(__a0, &json!({"effort": "low"}), "effort still sent");
    let mut disabled = gpt.clone();
    disabled.caps.compat = Compat {
        prompt_cache_key_mode: PromptCacheKeyMode::Disabled,
        ..Compat::default()
    };
    let b = body(WireKind::Responses, &disabled, &req, &opts);
    assert!(b.get("prompt_cache_key").is_none());
    let __a0 = &b["prompt_cache_retention"];
    veq(__a0, &json!("24h"), "retention kept");
    let mut muted = gpt;
    muted.caps = ModelCaps::default();
    let b = body(WireKind::Responses, &muted, &req, &opts);
    assert!(b.get("reasoning").is_none());
    assert!(b.get("service_tier").is_none());
    veq(&b["prompt_cache_key"], &json!("sess"), "muted key");
}
#[test]
fn config_bind_wire_compat_responses_strict() {
    let mut req = hi_request("gpt-5", 128);
    req.system = None;
    let schema = json!({"type": "object"});
    req.tools = std::sync::Arc::new(vec![ToolDef::new("get_weather", "weather", schema)]);
    let body_of = |strict: bool| {
        let compat = Compat {
            supports_strict_mode: strict,
            ..Compat::default()
        };
        let caps = ModelCaps {
            compat,
            ..ModelCaps::default()
        };
        let spec = model_spec_caps("gpt-5", WireApi::Responses, OPENAI_URL, "k", caps);
        body(WireKind::Responses, &spec, &req, &WireOptions::default())
    };
    let strict = &body_of(false)["tools"][0]["strict"];
    veq(strict, &json!(false), "strict off");
    let strict = &body_of(true)["tools"][0]["strict"];
    veq(strict, &json!(true), "strict on");
}
#[test]
fn wire_responses_build_request() {
    let schema =
        json!({"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]});
    let req = Request {
        model: "gpt-5".to_owned(),
        system: Some(std::sync::Arc::from("Be concise.")),
        messages: json!([
            {"role": "user", "content": [{"type": "text", "text": "Weather in Paris?"}]},
            {"role": "assistant", "content": [
                {"type": "thinking", "thinking": "check"},
                {"type": "text", "text": "I will check."},
                {"type": "tool_use", "id": "call_1", "name": "get_weather", "input": {"city": "Paris"}}
            ]},
            {"role": "user", "content": [{"type": "tool_result", "tool_use_id": "call_1", "content": "sunny", "is_error": true}]},
        ]),
        tools: std::sync::Arc::new(vec![ToolDef::new("get_weather", "Get weather.", schema)]),
        max_tokens: 512,
    };
    let __a0 = WireKind::Responses;
    let __a1 = &responses_spec();
    let out = build(__a0, __a1, "test-key", &req, &WireOptions::default()).expect("builds");
    assert_eq!(out.url, format!("{OPENAI_URL}/responses"));
    let headers = &out.headers;
    let h = |k: &str, v: &str| headers.contains(&(k.to_owned(), v.to_owned()));
    assert!(h("authorization", "Bearer test-key"), "{headers:?}");
    assert!(h("content-type", "application/json"));
    assert!(h("accept", "text/event-stream"));
    let b: Value = serde_json::from_slice(&out.body).expect("JSON");
    veq(&b["model"], &json!("gpt-5"), "model");
    veq(&b["stream"], &json!(true), "stream");
    veq(&b["store"], &json!(false), "store");
    veq(&b["instructions"], &json!("Be concise."), "instructions");
    veq(&b["max_output_tokens"], &json!(512), "max output");
    veq(&b["parallel_tool_calls"], &json!(true), "parallel");
    veq(&b["tool_choice"], &json!("auto"), "tool choice");
    let input = b["input"].as_array().expect("input array");
    assert_eq!(input[0]["role"], json!("user"), "{input:?}");
    let w = json!({"type": "input_text", "text": "Weather in Paris?"});
    veq(&input[0]["content"][0], &w, "input text");
    veq(&input[1]["type"], &json!("message"), "assistant message");
    let w = json!({"type": "output_text", "text": "I will check."});
    veq(&input[1]["content"][0], &w, "output text");
    veq(&input[2]["type"], &json!("function_call"), "call type");
    veq(&input[2]["call_id"], &json!("call_1"), "call id");
    veq(&input[2]["name"], &json!("get_weather"), "call name");
    let __a0 = &input[2]["arguments"];
    veq(__a0, &json!("{\"city\":\"Paris\"}"), "args");
    let __a0 = &input[3]["type"];
    veq(__a0, &json!("function_call_output"), "output type");
    veq(&input[3]["call_id"], &json!("call_1"), "output call id");
    let __a0 = &input[3]["output"];
    veq(__a0, &json!("[tool error]\nsunny"), "error output");
    let tool = &b["tools"][0];
    veq(&tool["type"], &json!("function"), "tool type");
    veq(&tool["name"], &json!("get_weather"), "tool name");
    veq(&tool["strict"], &json!(false), "tool strict");
    let __a0 = &tool["parameters"]["required"];
    veq(__a0, &json!(["city"]), "tool required");
}
#[test]
fn wire_responses_sse_parse() {
    const FIXTURE: &str = concat!(
        "event: response.created\ndata: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-5\",\"status\":\"in_progress\"}}\n\n",
        "event: response.output_item.added\ndata: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"reasoning\",\"id\":\"rs_1\"}}\n\n",
        "event: response.reasoning_summary_text.delta\ndata: {\"type\":\"response.reasoning_summary_text.delta\",\"output_index\":0,\"delta\":\"Checking \"}\n\n",
        "data: {\"type\":\"response.reasoning_summary_text.delta\",\"output_index\":0,\"delta\":\"weather.\"}\n\n",
        "data: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"reasoning\",\"id\":\"rs_1\"}}\n\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"message\",\"id\":\"msg_1\"}}\n\n",
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"delta\":\"I'll check.\"}\n\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":2,\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"get_weather\",\"arguments\":\"\"}}\n\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":2,\"delta\":\"{\\\"city\\\":\"}\n\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":2,\"delta\":\" \\\"Paris\\\"}\"}\n\n",
        "data: {\"type\":\"response.output_item.done\",\"output_index\":2,\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"get_weather\",\"arguments\":\"{\\\"city\\\": \\\"Paris\\\"}\"}}\n\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-5\",\"status\":\"completed\",\"usage\":{\"input_tokens\":10,\"output_tokens\":5}}}\n\n",
    );
    let mut parser = SseParser::new();
    let mut resp = ResponsesParser::new();
    let mut deltas = Vec::new();
    let split = FIXTURE.len() / 2;
    parser.feed(&FIXTURE.as_bytes()[..split], |ev| {
        deltas.extend(resp.handle(&ev).expect("event parses"));
    });
    parser.feed(&FIXTURE.as_bytes()[split..], |ev| {
        deltas.extend(resp.handle(&ev).expect("event parses"));
    });
    parser.finish(|ev| deltas.extend(resp.handle(&ev).expect("event parses")));
    let result = resp.finish().expect("finish");
    assert_eq!(delta_thinking(&deltas), "Checking weather.");
    assert_eq!(delta_text(&deltas), "I'll check.");
    assert_eq!(result.thinking, "Checking weather.");
    assert_eq!(result.text, "I'll check.");
    let call = &result.tool_calls[0];
    assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
    assert_eq!(call.id, "call_1");
    assert_eq!(call.name, "get_weather");
    assert_eq!(call.arguments, "{\"city\": \"Paris\"}");
    assert_eq!(call.args(), Some(json!({"city": "Paris"})));
    assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
    assert_eq!(result.usage.input_tokens, 10);
    assert_eq!(result.usage.output_tokens, 5);
    assert_eq!(result.message_id.as_deref(), Some("resp_1"));
    assert_eq!(result.model.as_deref(), Some("gpt-5"));
    assert!(!result.cutoff);
    let mut failing = ResponsesParser::new();
    let data = "{\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"server_error\",\"message\":\"boom\"}}}";
    let ev = SseEvent {
        name: None,
        data: data.to_owned(),
    };
    let err = failing.handle(&ev).expect_err("failed event errors");
    assert!(err.retryable, "{err:?}");
    assert!(err.message.contains("boom"), "{err:?}");
}
