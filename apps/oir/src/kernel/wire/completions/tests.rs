use super::build_request;

mod emit;
mod images;
mod suite {
    use crate::kernel::transport::SseParser;
    use crate::kernel::wire::completions::CompletionsParser;

    /// Offline copy of the gateway measured SSE shape (shortened values),
    /// same shape as probes/sse FIXTURE.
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
        use crate::kernel::llm::StreamDelta;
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
        assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
        let call = &result.tool_calls[0];
        assert_eq!(call.id, "call_paris");
        assert_eq!(call.name, "get_weather");
        assert_eq!(call.arguments, "{\"city\": \"Paris\"}");
        assert_eq!(call.args(), Some(serde_json::json!({"city": "Paris"})));
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.input_tokens, 123);
        assert_eq!(result.usage.output_tokens, 45);
        assert_eq!(result.usage.total_tokens(), 168);
        assert!(!result.cutoff, "[DONE] seen");
        let text_deltas: String = deltas
            .iter()
            .filter_map(|d| match d {
                StreamDelta::Text(t) => Some(t.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text_deltas, result.text);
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
        use crate::kernel::catalog::PromptCacheKeyMode;
        use crate::kernel::catalog::{Credential, FastMode, ModelCaps, ModelSpec, WireApi};
        use crate::kernel::config::CacheRetention;
        use crate::kernel::llm::Request;
        use crate::kernel::wire::WireOptions;

        let acme = ModelSpec {
            id: "group/flash".to_owned(),
            wire: WireApi::Completions,
            base_url: "http://gateway:3425/v1".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                efforts: vec![],
                fast: FastMode::None,
                fast_tier: String::new(),
                ..ModelCaps::default()
            },
        };
        let req = Request {
            model: "group/flash".to_owned(),
            system: Some(std::sync::Arc::from("sys")),
            messages: serde_json::json!([
                {"role": "user", "content": [{"type": "text", "text": "hi"}]}
            ]),
            tools: std::sync::Arc::default(),
            max_tokens: 128,
        };
        let body_of = |spec: &ModelSpec, opts: &WireOptions| {
            let built = super::build_request(spec, "k", &req, opts).expect("builds");
            serde_json::from_slice::<serde_json::Value>(&built.body).expect("JSON body")
        };

        let mut tiered = acme.clone();
        tiered.caps = ModelCaps {
            reasoning: true,
            efforts: vec![],
            fast: FastMode::ServiceTier,
            fast_tier: "priority".to_owned(),
            ..ModelCaps::default()
        };
        let opts = WireOptions {
            effort: "low".to_owned(),
            fast: true,
            cache_retention: CacheRetention::Long,
            cache_key: "sess-1\nsecond".to_owned(),
        };
        let body = body_of(&tiered, &opts);
        assert_eq!(body["reasoning_effort"], serde_json::json!("low"));
        assert_eq!(body["service_tier"], serde_json::json!("priority"));
        assert_eq!(body["prompt_cache_key"], serde_json::json!("sess-1"));
        assert_eq!(body["prompt_cache_retention"], serde_json::json!("24h"));

        // Short + Auto on a custom base_url: no key and no retention.
        let five = WireOptions {
            cache_retention: CacheRetention::Short,
            ..opts.clone()
        };
        let body = body_of(&tiered, &five);
        assert!(body.get("prompt_cache_key").is_none());
        assert!(body.get("prompt_cache_retention").is_none());
        // Enabled at Short sends the key; Disabled at Long keeps only retention.
        let mut enabled = tiered.clone();
        enabled.caps.compat.prompt_cache_key_mode = PromptCacheKeyMode::Enabled;
        let body = body_of(&enabled, &five);
        assert_eq!(body["prompt_cache_key"], serde_json::json!("sess-1"));
        assert!(body.get("prompt_cache_retention").is_none());
        let mut disabled = tiered.clone();
        disabled.caps.compat.prompt_cache_key_mode = PromptCacheKeyMode::Disabled;
        let body = body_of(&disabled, &opts);
        assert!(body.get("prompt_cache_key").is_none());
        assert_eq!(body["prompt_cache_retention"], serde_json::json!("24h"));
        // Auto at api.openai.com sends the key at Short; no-long-support drops both at Long.
        let mut openai = tiered.clone();
        openai.base_url = "https://api.openai.com/v1".to_owned();
        assert_eq!(
            body_of(&openai, &five)["prompt_cache_key"],
            serde_json::json!("sess-1")
        );
        let mut no_long = tiered.clone();
        no_long.caps.compat.supports_long_cache_retention = false;
        let body = body_of(&no_long, &opts);
        assert!(body.get("prompt_cache_key").is_none());
        assert!(body.get("prompt_cache_retention").is_none());

        // Off suppresses both cache fields; acme caps send no service_tier.
        let off = WireOptions {
            fast: true,
            cache_retention: CacheRetention::None,
            ..opts.clone()
        };
        let body = body_of(&acme, &off);
        assert!(body.get("prompt_cache_key").is_none());
        assert!(body.get("prompt_cache_retention").is_none());
        assert!(
            body.get("service_tier").is_none(),
            "acme must not send service_tier: {body}"
        );
        assert_eq!(body["reasoning_effort"], serde_json::json!("low"));

        // Conservative caps emit no reasoning/fast fields.
        let mut muted = acme;
        muted.caps = ModelCaps::default();
        let body = body_of(&muted, &opts);
        assert!(body.get("reasoning_effort").is_none());
        assert!(body.get("service_tier").is_none());
        assert_eq!(body["prompt_cache_key"], serde_json::json!("sess-1"));
    }

    #[test]
    fn config_bind_wire_compat_completions() {
        use crate::kernel::catalog::{
            Compat, Credential, MaxTokensField, ModelCaps, ModelSpec, WireApi,
        };
        use crate::kernel::llm::Request;
        use crate::kernel::wire::WireOptions;

        let req = Request {
            model: "group/flash".to_owned(),
            system: Some(std::sync::Arc::from("sys")),
            messages: serde_json::json!([
                {"role": "user", "content": [{"type": "text", "text": "hi"}]}
            ]),
            tools: std::sync::Arc::default(),
            max_tokens: 512,
        };
        let body_of = |compat: Compat| {
            let spec = ModelSpec {
                id: "group/flash".to_owned(),
                wire: WireApi::Completions,
                base_url: "http://x/v1".to_owned(),
                credential: Credential::ApiKey("k".to_owned()),
                caps: ModelCaps {
                    reasoning: true,
                    compat,
                    ..ModelCaps::default()
                },
            };
            let opts = WireOptions {
                effort: "low".to_owned(),
                ..WireOptions::default()
            };
            let built = super::build_request(&spec, "k", &req, &opts).expect("builds");
            serde_json::from_slice::<serde_json::Value>(&built.body).expect("JSON body")
        };

        // Defaults: max_tokens, system role, reasoning_effort, stream_options.
        let body = body_of(Compat::default());
        assert_eq!(body["max_tokens"], serde_json::json!(512));
        assert!(body.get("max_completion_tokens").is_none());
        assert_eq!(body["messages"][0]["role"], serde_json::json!("system"));
        assert_eq!(body["reasoning_effort"], serde_json::json!("low"));
        assert_eq!(
            body["stream_options"]["include_usage"],
            serde_json::json!(true)
        );

        // All four switches flipped.
        let body = body_of(Compat {
            max_tokens_field: MaxTokensField::MaxCompletionTokens,
            supports_developer_role: true,
            supports_reasoning_effort: false,
            supports_usage_in_streaming: false,
            supports_strict_mode: false,
            send_session_affinity_headers: false,
            ..Compat::default()
        });
        assert_eq!(body["max_completion_tokens"], serde_json::json!(512));
        assert!(body.get("max_tokens").is_none(), "{body}");
        assert_eq!(body["messages"][0]["role"], serde_json::json!("developer"));
        assert!(body.get("reasoning_effort").is_none(), "{body}");
        assert!(body.get("stream_options").is_none(), "{body}");
    }

    #[test]
    fn wire_completions_build_request_shape() {
        use crate::kernel::catalog::{Credential, FastMode, ModelCaps, ModelSpec, WireApi};
        use crate::kernel::llm::{Request, ToolDef};
        use crate::kernel::wire::WireOptions;
        let spec = ModelSpec {
            id: "group/flash".to_owned(),
            wire: WireApi::Completions,
            base_url: "http://gateway:3425/v1".to_owned(),
            credential: Credential::ApiKey("k".to_owned()),
            caps: ModelCaps {
                reasoning: true,
                efforts: vec![],
                fast: FastMode::None,
                fast_tier: String::new(),
                ..ModelCaps::default()
            },
        };
        let req = Request {
            model: "group/flash".to_owned(),
            system: Some(std::sync::Arc::from("sys")),
            messages: serde_json::json!([
                {"role": "user", "content": [{"type": "text", "text": "hi"}]},
                {"role": "assistant", "content": [{"type": "tool_use", "id": "c1", "name": "get_weather", "input": {"city": "Paris"}}]},
            ]),
            tools: std::sync::Arc::new(vec![ToolDef::new(
                "get_weather",
                "weather",
                serde_json::json!({"type": "object"}),
            )]),
            max_tokens: 256,
        };
        let built =
            super::build_request(&spec, "k", &req, &WireOptions::default()).expect("builds");
        assert_eq!(built.url, "http://gateway:3425/v1/chat/completions");
        assert!(
            built
                .headers
                .contains(&("authorization".to_owned(), "Bearer k".to_owned()))
        );
        let body: serde_json::Value = serde_json::from_slice(&built.body).expect("json");
        assert_eq!(body["stream"], serde_json::json!(true));
        assert_eq!(
            body["stream_options"]["include_usage"],
            serde_json::json!(true)
        );
        assert_eq!(body["messages"][0]["role"], serde_json::json!("system"));
        assert_eq!(
            body["messages"][2]["tool_calls"][0]["function"]["name"],
            serde_json::json!("get_weather")
        );
        assert_eq!(body["tools"][0]["type"], serde_json::json!("function"));
    }
}
