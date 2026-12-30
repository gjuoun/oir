use super::build_request;

mod images;
mod suite {
    use serde_json::json;

    use crate::kernel::catalog::{Credential, ModelCaps, ModelSpec, WireApi};
    use crate::kernel::llm::{Request, StreamDelta, ToolDef};
    use crate::kernel::transport::{SseEvent, SseParser};
    use crate::kernel::wire::WireOptions;
    use crate::kernel::wire::responses::ResponsesParser;

    fn spec() -> ModelSpec {
        ModelSpec {
            id: "gpt-5".to_owned(),
            wire: WireApi::Responses,
            base_url: "https://api.openai.com/v1".to_owned(),
            credential: Credential::ApiKey("openai".to_owned()),
            caps: ModelCaps::default(),
        }
    }

    #[test]
    fn config_bind_wire_responses_fields() {
        use crate::kernel::catalog::{Compat, PromptCacheKeyMode};
        use crate::kernel::catalog::{Credential, FastMode, ModelCaps, ModelSpec, WireApi};
        use crate::kernel::config::CacheRetention;
        use crate::kernel::llm::Request;
        use crate::kernel::wire::WireOptions;

        let gpt = ModelSpec {
            id: "gpt-5".to_owned(),
            wire: WireApi::Responses,
            base_url: "https://api.openai.com/v1".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                efforts: vec![],
                fast: FastMode::ServiceTier,
                fast_tier: "priority".to_owned(),
                ..ModelCaps::default()
            },
        };
        let req = Request {
            model: "gpt-5".to_owned(),
            system: Some(std::sync::Arc::from("sys")),
            messages: json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
            tools: std::sync::Arc::default(),
            max_tokens: 128,
        };
        let body_of = |spec: &crate::kernel::catalog::ModelSpec, opts: &WireOptions| {
            let built = super::build_request(spec, "k", &req, opts).expect("builds");
            serde_json::from_slice::<serde_json::Value>(&built.body).expect("JSON body")
        };

        let opts = WireOptions {
            effort: "low".to_owned(),
            fast: true,
            cache_retention: CacheRetention::Long,
            cache_key: "sess\nsecond".to_owned(),
        };
        let body = body_of(&gpt, &opts);
        assert_eq!(body["reasoning"], json!({"effort": "low"}));
        assert_eq!(body["service_tier"], json!("priority"));
        assert_eq!(body["prompt_cache_key"], json!("sess"));
        assert_eq!(body["prompt_cache_retention"], json!("24h"));

        // Short: Auto sends the key (responses mode), without retention.
        let five = WireOptions {
            cache_retention: CacheRetention::Short,
            ..opts.clone()
        };
        let body = body_of(&gpt, &five);
        assert_eq!(body["prompt_cache_key"], json!("sess"));
        assert!(body.get("prompt_cache_retention").is_none());

        // None + fast off: no cache or fast fields, effort still sent.
        let off = WireOptions {
            fast: false,
            cache_retention: CacheRetention::None,
            ..opts.clone()
        };
        let body = body_of(&gpt, &off);
        assert!(body.get("prompt_cache_key").is_none());
        assert!(body.get("prompt_cache_retention").is_none());
        assert!(body.get("service_tier").is_none());
        assert_eq!(body["reasoning"], json!({"effort": "low"}));
        // Disabled mode at Long: no key, retention still sent.
        let mut disabled = gpt.clone();
        disabled.caps.compat = Compat {
            prompt_cache_key_mode: PromptCacheKeyMode::Disabled,
            ..Compat::default()
        };
        let body = body_of(&disabled, &opts);
        assert!(body.get("prompt_cache_key").is_none());
        assert_eq!(body["prompt_cache_retention"], json!("24h"));

        // Conservative caps: no reasoning / fast fields.
        let mut muted = gpt;
        muted.caps = ModelCaps::default();
        let body = body_of(&muted, &opts);
        assert!(body.get("reasoning").is_none());
        assert!(body.get("service_tier").is_none());
        assert_eq!(body["prompt_cache_key"], json!("sess"));
    }

    #[test]
    fn config_bind_wire_compat_responses_strict() {
        use crate::kernel::catalog::{Compat, Credential, ModelCaps, ModelSpec, WireApi};
        use crate::kernel::llm::{Request, ToolDef};
        use crate::kernel::wire::WireOptions;

        let req = Request {
            model: "gpt-5".to_owned(),
            system: None,
            messages: json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
            tools: std::sync::Arc::new(vec![ToolDef::new(
                "get_weather",
                "weather",
                json!({"type": "object"}),
            )]),
            max_tokens: 128,
        };
        let body_of = |strict: bool| {
            let spec = ModelSpec {
                id: "gpt-5".to_owned(),
                wire: WireApi::Responses,
                base_url: "https://api.openai.com/v1".to_owned(),
                credential: Credential::ApiKey("k".to_owned()),
                caps: ModelCaps {
                    compat: Compat {
                        supports_strict_mode: strict,
                        ..Compat::default()
                    },
                    ..ModelCaps::default()
                },
            };
            let built =
                super::build_request(&spec, "k", &req, &WireOptions::default()).expect("builds");
            serde_json::from_slice::<serde_json::Value>(&built.body).expect("JSON body")
        };
        assert_eq!(body_of(false)["tools"][0]["strict"], json!(false));
        assert_eq!(body_of(true)["tools"][0]["strict"], json!(true));
    }

    #[test]
    fn wire_responses_build_request() {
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
            tools: std::sync::Arc::new(vec![ToolDef::new(
                "get_weather",
                "Get weather.",
                json!({"type": "object", "properties": {"city": {"type": "string"}}, "required": ["city"]}),
            )]),
            max_tokens: 512,
        };
        let built = super::build_request(&spec(), "test-key", &req, &WireOptions::default())
            .expect("builds");
        assert_eq!(built.url, "https://api.openai.com/v1/responses");
        assert!(
            built
                .headers
                .contains(&("authorization".to_owned(), "Bearer test-key".to_owned())),
            "{:?}",
            built.headers
        );
        assert!(
            built
                .headers
                .contains(&("content-type".to_owned(), "application/json".to_owned()))
        );
        assert!(
            built
                .headers
                .contains(&("accept".to_owned(), "text/event-stream".to_owned()))
        );
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("JSON");
        assert_eq!(body["model"], json!("gpt-5"));
        assert_eq!(body["stream"], json!(true));
        assert_eq!(body["store"], json!(false));
        assert_eq!(body["instructions"], json!("Be concise."));
        assert_eq!(body["max_output_tokens"], json!(512));
        assert_eq!(body["parallel_tool_calls"], json!(true));
        assert_eq!(body["tool_choice"], json!("auto"));
        let input = body["input"].as_array().expect("input array");
        assert_eq!(input[0]["role"], json!("user"), "{input:?}");
        assert_eq!(
            input[0]["content"][0],
            json!({"type": "input_text", "text": "Weather in Paris?"})
        );
        assert_eq!(input[1]["type"], json!("message"));
        assert_eq!(
            input[1]["content"][0],
            json!({"type": "output_text", "text": "I will check."})
        );
        assert_eq!(input[2]["type"], json!("function_call"));
        assert_eq!(input[2]["call_id"], json!("call_1"));
        assert_eq!(input[2]["name"], json!("get_weather"));
        assert_eq!(input[2]["arguments"], json!("{\"city\":\"Paris\"}"));
        assert_eq!(input[3]["type"], json!("function_call_output"));
        assert_eq!(input[3]["call_id"], json!("call_1"));
        assert_eq!(input[3]["output"], json!("[tool error]\nsunny"));
        assert_eq!(body["tools"][0]["type"], json!("function"));
        assert_eq!(body["tools"][0]["name"], json!("get_weather"));
        assert_eq!(body["tools"][0]["strict"], json!(false));
        assert_eq!(body["tools"][0]["parameters"]["required"], json!(["city"]));
    }

    #[test]
    fn wire_responses_sse_parse() {
        const FIXTURE: &str = concat!(
            "event: response.created\n",
            "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-5\",\"status\":\"in_progress\"}}\n\n",
            "event: response.output_item.added\n",
            "data: {\"type\":\"response.output_item.added\",\"output_index\":0,\"item\":{\"type\":\"reasoning\",\"id\":\"rs_1\"}}\n\n",
            "event: response.reasoning_summary_text.delta\n",
            "data: {\"type\":\"response.reasoning_summary_text.delta\",\"output_index\":0,\"delta\":\"Checking \"}\n\n",
            "data: {\"type\":\"response.reasoning_summary_text.delta\",\"output_index\":0,\"delta\":\"weather.\"}\n\n",
            "data: {\"type\":\"response.output_item.done\",\"output_index\":0,\"item\":{\"type\":\"reasoning\",\"id\":\"rs_1\"}}\n\n",
            "data: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"message\",\"id\":\"msg_1\"}}\n\n",
            "data: {\"type\":\"response.output_text.delta\",\"output_index\":1,\"delta\":\"I'll check.\"}\n\n",
            "data: {\"type\":\"response.output_item.added\",\"output_index\":2,\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"get_weather\",\"arguments\":\"\"}}\n\n",
            "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":2,\"delta\":\"{\\\"city\\\":\"}}\n\n",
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
        let thinking: String = deltas
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Thinking(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        let text: String = deltas
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(thinking, "Checking weather.");
        assert_eq!(text, "I'll check.");
        assert_eq!(result.thinking, "Checking weather.");
        assert_eq!(result.text, "I'll check.");
        assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
        assert_eq!(result.tool_calls[0].id, "call_1");
        assert_eq!(result.tool_calls[0].name, "get_weather");
        assert_eq!(result.tool_calls[0].arguments, "{\"city\": \"Paris\"}");
        assert_eq!(result.tool_calls[0].args(), Some(json!({"city": "Paris"})));
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.input_tokens, 10);
        assert_eq!(result.usage.output_tokens, 5);
        assert_eq!(result.message_id.as_deref(), Some("resp_1"));
        assert_eq!(result.model.as_deref(), Some("gpt-5"));
        assert!(!result.cutoff);
        // Failure mapping: server_error is retryable.
        let mut failing = ResponsesParser::new();
        let ev = SseEvent { name: None, data: "{\"type\":\"response.failed\",\"response\":{\"error\":{\"code\":\"server_error\",\"message\":\"boom\"}}}".to_owned() };
        let err = failing.handle(&ev).expect_err("failed event errors");
        assert!(err.retryable, "{err:?}");
        assert!(err.message.contains("boom"), "{err:?}");
    }
}
