use crate::kernel::llm::{Request, StreamDelta, ToolDef, stream_with};

mod suite {
    /// Live magpie streaming check. Ignored by default; rerun with:
    /// cargo test -p oir live_magpie_stream -- --ignored --nocapture
    /// Requires MAGPIE_API_KEY in the environment and network reachability
    /// to the magpie gateway. Never prints the credential.
    #[tokio::test]
    #[ignore = "live magpie gateway; requires MAGPIE_API_KEY and network"]
    async fn live_magpie_stream() {
        use std::cell::RefCell;
        use tokio_util::sync::CancellationToken;

        let req = super::Request {
            model: "group/flash".to_owned(),
            system: None,
            messages: serde_json::json!([
                {"role": "user", "content": [{"type": "text", "text": "In one short sentence say you will check the weather, then call get_weather for Paris."}]}
            ]),
            tools: std::sync::Arc::new(vec![super::ToolDef::new(
                "get_weather",
                "Get the current weather for a city.",
                serde_json::json!({
                    "type": "object",
                    "properties": {"city": {"type": "string", "description": "City name"}},
                    "required": ["city"],
                }),
            )]),
            max_tokens: 400,
        };
        let deltas: RefCell<Vec<super::StreamDelta>> = RefCell::new(Vec::new());
        let cancel = CancellationToken::new();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(180),
            super::stream_with(
                &req,
                |d| deltas.borrow_mut().push(d),
                &cancel,
                &crate::kernel::llm::StreamOptions {
                    spec: Some(crate::kernel::catalog::ModelSpec {
                        id: "group/flash".to_owned(),
                        wire: crate::kernel::catalog::WireApi::Completions,
                        base_url: "http://qinglong:3425/v1".to_owned(),
                        credential: crate::kernel::catalog::Credential::ApiKeyEnv(
                            "MAGPIE_API_KEY".to_owned(),
                        ),
                        caps: crate::kernel::catalog::ModelCaps {
                            reasoning: true,
                            efforts: vec![],
                            fast: crate::kernel::catalog::FastMode::None,
                            fast_tier: String::new(),
                            ..crate::kernel::catalog::ModelCaps::default()
                        },
                    }),
                    ..crate::kernel::llm::StreamOptions::default()
                },
            ),
        )
        .await
        .expect("live stream finished within timeout")
        .expect("live stream ok");
        let text_chars = result.text.chars().count();
        let thinking_chars = result.thinking.chars().count();
        assert!(!result.text.is_empty(), "live text is empty");
        assert_eq!(
            result.tool_calls.len(),
            1,
            "expected exactly one tool call, got {:?}",
            result.tool_calls
        );
        let call = &result.tool_calls[0];
        assert_eq!(call.name, "get_weather");
        let args = call.args().expect("tool arguments are valid JSON");
        assert!(
            args.get("city")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|c| !c.is_empty()),
            "tool arguments missing city: {args}"
        );
        assert!(!result.usage.is_zero(), "usage is zero: {:?}", result.usage);
        println!(
            "live_magpie_stream text={text_chars} thinking_chars={thinking_chars} tool_call={} args={} usage={}/{}",
            call.name, call.arguments, result.usage.input_tokens, result.usage.output_tokens
        );
    }
}
