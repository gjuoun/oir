use super::build_request;

mod suite {
    use serde_json::json;

    use crate::kernel::catalog::{Credential, FastMode, ModelCaps, ModelSpec, WireApi};
    use crate::kernel::llm::{Request, ToolDef};
    use crate::kernel::wire::WireOptions;

    #[test]
    fn wire_anthropic_sse_parse() {
        use crate::kernel::llm::StreamDelta;
        use crate::kernel::transport::SseParser;
        use crate::kernel::wire::anthropic::AnthropicParser;

        // Recorded-shape fixture (shortened): thinking + text + tool_use,
        // stop_reason tool_use, usage, message_stop.
        const FIXTURE: &str = concat!(
            "event: message_start\n",
            "data: {\"type\":\"message_start\",\"message\":{\"id\":\"msg_1\",\"model\":\"claude-sonnet-4-5\",\"usage\":{\"input_tokens\":25,\"output_tokens\":1}}}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"Checking Paris. \"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"get_weather\",\"input\":{}}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"city\\\":\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\" \\\"Paris\\\"}\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":1}\n\n",
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":2,\"content_block\":{\"type\":\"text\",\"text\":\"\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":2,\"delta\":{\"type\":\"text_delta\",\"text\":\"I'll check.\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":2}\n\n",
            "event: message_delta\n",
            "data: {\"type\":\"message_delta\",\"delta\":{\"stop_reason\":\"tool_use\"},\"usage\":{\"output_tokens\":42}}\n\n",
            "event: message_stop\n",
            "data: {\"type\":\"message_stop\"}\n\n",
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
        let text: String = deltas
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let thinking: String = deltas
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Thinking(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(thinking, "Checking Paris. ");
        assert_eq!(text, "I'll check.");
        assert_eq!(result.text, "I'll check.");
        assert_eq!(result.thinking, "Checking Paris. ");
        assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
        let call = &result.tool_calls[0];
        assert_eq!(call.id, "toolu_1");
        assert_eq!(call.name, "get_weather");
        assert_eq!(call.arguments, "{\"city\": \"Paris\"}");
        assert_eq!(call.args(), Some(serde_json::json!({"city": "Paris"})));
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.input_tokens, 25);
        assert_eq!(result.usage.output_tokens, 42);
        assert_eq!(result.message_id.as_deref(), Some("msg_1"));
        assert!(!result.cutoff, "message_stop seen, not cut off");
        // ToolCall deltas carry id/name once and args fragments after.
        let tool_deltas: Vec<&StreamDelta> = deltas
            .iter()
            .filter(|d| matches!(d, StreamDelta::ToolCall { .. }))
            .collect();
        assert_ne!(tool_deltas, Vec::<&StreamDelta>::new());
    }

    #[test]
    fn config_bind_wire_anthropic_fields() {
        use crate::kernel::config::CacheRetention;
        use crate::kernel::wire::WireOptions;

        let spec = ModelSpec {
            id: "claude-sonnet-4-5".to_owned(),
            wire: WireApi::Anthropic,
            base_url: "https://api.anthropic.com/v1".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                efforts: vec![],
                fast: FastMode::Speed,
                fast_tier: String::new(),
                ..ModelCaps::default()
            },
        };
        let req = Request {
            model: "claude-sonnet-4-5".to_owned(),
            system: Some(std::sync::Arc::from("sys")),
            messages: json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
            tools: std::sync::Arc::default(),
            max_tokens: 128,
        };
        let body_of = |opts: &WireOptions, spec: &crate::kernel::catalog::ModelSpec| {
            let built = super::build_request(spec, "k", &req, opts).expect("builds");
            serde_json::from_slice::<serde_json::Value>(&built.body).expect("JSON body")
        };

        let opts = WireOptions {
            effort: "low".to_owned(),
            fast: true,
            cache_retention: CacheRetention::Long,
            cache_key: "sess".to_owned(),
        };
        let body = body_of(&opts, &spec);
        assert_eq!(body["output_config"], json!({"effort": "low"}));
        assert_eq!(body["speed"], json!("fast"));
        assert_eq!(
            body["system"][0]["cache_control"],
            json!({"type": "ephemeral", "ttl": "1h"})
        );
        assert!(
            body.get("cache_control").is_none(),
            "no top-level marker: {body}"
        );
        assert_eq!(
            body["messages"][0]["content"][0]["cache_control"],
            json!({"type": "ephemeral", "ttl": "1h"})
        );
        let five = WireOptions {
            cache_retention: CacheRetention::Short,
            ..opts.clone()
        };
        let body = body_of(&five, &spec);
        assert_eq!(
            body["system"][0]["cache_control"],
            json!({"type": "ephemeral"})
        );
        assert!(body["system"][0]["cache_control"].get("ttl").is_none());

        let off = WireOptions {
            fast: false,
            cache_retention: CacheRetention::None,
            ..opts.clone()
        };
        let body = body_of(&off, &spec);
        assert_eq!(body["system"], json!("sys"));
        assert!(body.get("cache_control").is_none());
        assert!(
            body["messages"][0]["content"][0]
                .get("cache_control")
                .is_none()
        );
        assert!(body.get("speed").is_none());

        let mut muted = spec;
        muted.caps = ModelCaps::default();
        let body = body_of(&opts, &muted);
        assert!(body.get("output_config").is_none());
        assert!(body.get("speed").is_none());
        assert_eq!(
            body["system"][0]["cache_control"],
            json!({"type": "ephemeral", "ttl": "1h"})
        );
    }

    #[test]
    fn wire_anthropic_tool_result_images_in_content() {
        let spec = ModelSpec {
            id: "claude-sonnet-4-5".to_owned(),
            wire: WireApi::Anthropic,
            base_url: "https://api.anthropic.com/v1".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps::default(),
        };
        let req = Request {
            model: "claude-sonnet-4-5".to_owned(),
            system: None,
            messages: json!([
                {"role": "user", "content": [{"type": "text", "text": "看这张图"}]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "toolu_1", "name": "read", "input": {"path": "pic.png"}}]},
                {"role": "user", "content": [
                    {"type": "tool_result", "tool_use_id": "toolu_1", "content": "[image/png image pic.png, 24 bytes, 2x1]",
                     "images": [{"media_type": "image/png", "data": "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}]},
                    {"type": "tool_result", "tool_use_id": "toolu_2", "content": "plain text result"}
                ]},
            ]),
            tools: std::sync::Arc::default(),
            max_tokens: 512,
        };
        let opts = WireOptions {
            cache_retention: crate::kernel::config::CacheRetention::None,
            ..WireOptions::default()
        };
        let built = super::build_request(&spec, "test-key", &req, &opts).expect("builds");
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("body is JSON");
        let blocks = body["messages"][2]["content"].as_array().expect("blocks");
        // the image-carrying result: text plus an image block in the content
        // array, and no leftover images key
        assert_eq!(blocks[0]["type"], json!("tool_result"));
        assert!(blocks[0].get("images").is_none(), "{blocks:?}");
        let parts = blocks[0]["content"].as_array().expect("content parts");
        assert_eq!(
            parts[0],
            json!({"type": "text", "text": "[image/png image pic.png, 24 bytes, 2x1]"})
        );
        assert_eq!(
            parts[1],
            json!({"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw0KGgoAAAAAAAAAAAAAAAIAAAAB"}})
        );
        // a result without images keeps the plain string content
        assert_eq!(blocks[1]["type"], json!("tool_result"));
        assert_eq!(blocks[1]["content"], json!("plain text result"));
    }

    #[test]
    fn wire_anthropic_build_request() {
        let spec = ModelSpec {
            id: "claude-sonnet-4-5".to_owned(),
            wire: WireApi::Anthropic,
            base_url: "https://api.anthropic.com/v1".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                efforts: vec![],
                fast: FastMode::Speed,
                fast_tier: String::new(),
                ..ModelCaps::default()
            },
        };
        let req = Request {
            model: "claude-sonnet-4-5".to_owned(),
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
            cache_retention: crate::kernel::config::CacheRetention::None,
            ..WireOptions::default()
        };
        let built = super::build_request(&spec, "test-key", &req, &opts).expect("builds");
        assert_eq!(built.url, "https://api.anthropic.com/v1/messages");
        assert!(
            built.headers.contains(&(
                "anthropic-version".to_owned(),
                crate::kernel::wire::anthropic::API_VERSION.to_owned()
            )),
            "{:?}",
            built.headers
        );
        assert!(
            built
                .headers
                .contains(&("x-api-key".to_owned(), "test-key".to_owned()))
        );
        assert!(
            built
                .headers
                .contains(&("content-type".to_owned(), "application/json".to_owned()))
        );
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("body is JSON");
        assert_eq!(body["model"], json!("claude-sonnet-4-5"));
        assert_eq!(body["max_tokens"], json!(512));
        assert_eq!(body["stream"], json!(true));
        assert_eq!(body["system"], json!("Be concise."));
        assert_eq!(
            body["messages"].as_array().expect("messages array").len(),
            2
        );
        assert_eq!(body["tools"][0]["name"], json!("get_weather"));
        assert_eq!(
            body["tools"][0]["input_schema"]["required"],
            json!(["city"])
        );
    }
}
