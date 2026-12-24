use crate::kernel::llm::{Request, StreamDelta, ToolDef, stream};

mod suite {
    /// Live magpie streaming check. Ignored by default; rerun with:
    /// cargo test -p oir live_magpie_stream -- --ignored --nocapture
    /// Requires keychain item oi/magpie and network reachability to the
    /// magpie gateway. Never prints the credential.
    #[tokio::test]
    #[ignore = "live magpie gateway; requires keychain oi/magpie and network"]
    async fn live_magpie_stream() {
        use std::cell::RefCell;
        use tokio_util::sync::CancellationToken;

        let req = super::Request {
            model: "group/flash".to_owned(),
            system: None,
            messages: serde_json::json!([
                {"role": "user", "content": [{"type": "text", "text": "In one short sentence say you will check the weather, then call get_weather for Paris."}]}
            ]),
            tools: vec![super::ToolDef::new(
                "get_weather",
                "Get the current weather for a city.",
                serde_json::json!({
                    "type": "object",
                    "properties": {"city": {"type": "string", "description": "City name"}},
                    "required": ["city"],
                }),
            )],
            max_tokens: 400,
        };
        let deltas: RefCell<Vec<super::StreamDelta>> = RefCell::new(Vec::new());
        let cancel = CancellationToken::new();
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(180),
            super::stream(req, |d| deltas.borrow_mut().push(d), &cancel),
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
