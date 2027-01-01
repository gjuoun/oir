use super::build_request;
mod suite {
    use crate::kernel::catalog::{FastMode, ModelCaps};
    use crate::kernel::config::CacheRetention;
    use crate::kernel::llm::{Request, StreamDelta, ToolDef};
    use crate::kernel::mcp::tests::fixtures::{anthropic_spec, request, wire_options};
    use crate::kernel::transport::SseParser;
    use crate::kernel::wire::WireOptions;
    use crate::kernel::wire::anthropic::{API_VERSION, AnthropicParser};
    use crate::kernel::wire::tests::{delta_text, delta_thinking, veq};
    use serde_json::json;
    const MODEL: &str = "claude-sonnet-4-5";
    #[test]
    fn wire_anthropic_sse_parse() {
        const FIXTURE: &str = concat!(
            "event: message_start\ndata: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"model\":\"claude-sonnet-4-5\",\"usage\":{\"input_tokens\":25,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Checking Paris. \"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"get_weather\",\"input\":{}}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"city\\\":\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\" \\\"Paris\\\"}\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
            "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"text_delta\",\"text\":\"I'll check.\"}}\n\n",
            "event: content_block_stop\ndata: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
            "event: message_delta\ndata: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":42}}\n\n",
            "event: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
        );
        let mut parser = SseParser::new();
        let mut anthropic = AnthropicParser::new();
        let mut deltas = Vec::new();
        parser.feed(FIXTURE.as_bytes(), |ev| {
            deltas.extend(anthropic.handle(&ev).expect("event parses"));
        });
        parser.finish(|ev| {
            deltas.extend(anthropic.handle(&ev).expect("event parses"));
        });
        let result = anthropic.finish().expect("finish");
        assert_eq!(delta_thinking(&deltas), "Checking Paris. ");
        assert_eq!(delta_text(&deltas), "I'll check.");
        assert_eq!(result.text, "I'll check.");
        assert_eq!(result.thinking, "Checking Paris. ");
        assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
        let call = &result.tool_calls[0];
        assert_eq!(call.id, "toolu_1");
        assert_eq!(call.name, "get_weather");
        assert_eq!(call.arguments, "{\"city\": \"Paris\"}");
        assert_eq!(call.args(), Some(json!({"city": "Paris"})));
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.input_tokens, 25);
        assert_eq!(result.usage.output_tokens, 42);
        assert_eq!(result.message_id.as_deref(), Some("msg_1"));
        assert!(!result.cutoff, "message_stop seen, not cut off");
        let __g0 = deltas.iter();
        let __g1 = __g0.filter(|d| matches!(d, StreamDelta::ToolCall { .. }));
        let tool_deltas: Vec<&StreamDelta> = __g1.collect();
        assert_ne!(tool_deltas, Vec::<&StreamDelta>::new());
    }
    #[test]
    fn config_bind_wire_anthropic_fields() {
        let mut spec = anthropic_spec();
        spec.caps.reasoning = true;
        spec.caps.fast = FastMode::Speed;
        let msg = json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]);
        let req = request(MODEL, Some("sys"), msg, 128);
        let body_of = |opts: &WireOptions, spec: &crate::kernel::catalog::ModelSpec| {
            let built = super::build_request(spec, "k", &req, opts).expect("builds");
            serde_json::from_slice::<serde_json::Value>(&built.body).expect("JSON body")
        };
        let opts = wire_options("low", true, CacheRetention::Long, "sess");
        let b = body_of(&opts, &spec);
        veq(&b["output_config"], &json!({"effort": "low"}), "effort");
        veq(&b["speed"], &json!("fast"), "speed");
        let ttl = json!({"type": "ephemeral", "ttl": "1h"});
        assert_eq!(b["system"][0]["cache_control"], ttl);
        assert!(b.get("cache_control").is_none(), "no top-level marker: {b}");
        assert_eq!(b["messages"][0]["content"][0]["cache_control"], ttl);
        let five = WireOptions {
            cache_retention: CacheRetention::Short,
            ..opts.clone()
        };
        let b = body_of(&five, &spec);
        let short = json!({"type": "ephemeral"});
        assert_eq!(b["system"][0]["cache_control"], short);
        assert!(b["system"][0]["cache_control"].get("ttl").is_none());
        let off = WireOptions {
            fast: false,
            cache_retention: CacheRetention::None,
            ..opts.clone()
        };
        let b = body_of(&off, &spec);
        veq(&b["system"], &json!("sys"), "plain system");
        assert!(b.get("cache_control").is_none());
        assert!(
            b["messages"][0]["content"][0]
                .get("cache_control")
                .is_none()
        );
        assert!(b.get("speed").is_none());
        let mut muted = spec;
        muted.caps = ModelCaps::default();
        let b = body_of(&opts, &muted);
        assert!(b.get("output_config").is_none());
        assert!(b.get("speed").is_none());
        assert_eq!(b["system"][0]["cache_control"], ttl);
    }
    #[test]
    fn wire_anthropic_build_request() {
        let mut spec = anthropic_spec();
        spec.caps.reasoning = true;
        spec.caps.fast = FastMode::Speed;
        let req = Request {
            model: MODEL.to_owned(),
            system: Some(std::sync::Arc::from("Be concise.")),
            messages: json!([
                {"role": "user", "content": [{"type": "text", "text": "Weather in Paris?"}]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": "get_weather", "input": {"city": "Paris"}}]},
            ]),
            tools: std::sync::Arc::new(vec![ToolDef::new(
                "get_weather",
                "Get the current weather for a city.",
                json!({"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}),
            )]),
            max_tokens: 512,
        };
        let opts = WireOptions {
            cache_retention: CacheRetention::None,
            ..WireOptions::default()
        };
        let built = super::build_request(&spec, "test-key", &req, &opts).expect("builds");
        assert_eq!(built.url, "https://api.anthropic.com/v1/messages");
        let headers = &built.headers;
        let h = |k: &str, v: &str| headers.contains(&(k.to_owned(), v.to_owned()));
        assert!(h("anthropic-version", API_VERSION), "{headers:?}");
        assert!(h("x-api-key", "test-key"));
        assert!(h("content-type", "application/json"));
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("body is JSON");
        veq(&body["model"], &json!(MODEL), "model");
        veq(&body["max_tokens"], &json!(512), "max_tokens");
        veq(&body["stream"], &json!(true), "stream");
        veq(&body["system"], &json!("Be concise."), "system");
        let n = body["messages"].as_array().expect("messages array").len();
        assert_eq!(n, 2);
        let __a0 = &body["tools"][0]["name"];
        veq(__a0, &json!("get_weather"), "tool name");
        let required = &body["tools"][0]["input_schema"]["required"];
        veq(required, &json!(["city"]), "tool required");
    }
}
