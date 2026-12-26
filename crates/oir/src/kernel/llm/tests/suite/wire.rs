use crate::kernel::llm::ToolDef;

mod suite {
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;

    use tokio_util::sync::CancellationToken;

    use super::super::{http_response, mock_opts_for, start_mock_capturing};
    use crate::kernel::catalog::WireApi;
    use crate::kernel::llm::stream::stream_inner;
    use crate::kernel::llm::{Request, StreamDelta};

    #[tokio::test]
    async fn llm_wire_responses_mock_sse() {
        const SSE_RESPONSES: &str = concat!(
            "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-5\",\"status\":\"in_progress\"}}\n\n",
            "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"Hello \"}\n\n",
            "data: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"get_weather\",\"arguments\":\"\"}}\n\n",
            "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":1,\"delta\":\"{\\\"city\\\": \\\"Paris\\\"}\"}\n\n",
            "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"usage\":{\"input_tokens\":3,\"output_tokens\":2}}}\n\n",
        );
        let (base, count, requests, server) = start_mock_capturing(|_| {
            http_response(
                "200 OK",
                "content-type: text/event-stream\r\n",
                SSE_RESPONSES,
            )
        });
        let deltas: RefCell<Vec<StreamDelta>> = RefCell::new(Vec::new());
        let cancel = CancellationToken::new();
        let req = Request {
            model: "gpt-5".to_owned(),
            system: None,
            messages: serde_json::json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
            tools: std::sync::Arc::new(vec![super::ToolDef::new(
                "get_weather",
                "Get weather.",
                serde_json::json!({"type": "object", "properties": {"city": {"type": "string"}}}),
            )]),
            max_tokens: 256,
        };
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_inner(
                &req,
                |d| deltas.borrow_mut().push(d),
                &cancel,
                &mock_opts_for(base, "gpt-5", WireApi::Responses, "openai"),
            ),
        )
        .await
        .expect("no hang");
        server.abort();
        let result = result.expect("responses mock stream ok");
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let captured = requests.lock().expect("lock");
        assert_eq!(captured.len(), 1, "{captured:?}");
        assert!(
            captured[0].contains("/v1/responses"),
            "responses path: {}",
            captured[0]
        );
        assert!(
            captured[0].contains("gpt-5"),
            "model in body: {}",
            captured[0]
        );
        assert!(
            captured[0].contains("get_weather"),
            "tool in body: {}",
            captured[0]
        );
        drop(captured);
        assert_eq!(result.text, "Hello ");
        assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
        assert_eq!(result.tool_calls[0].name, "get_weather");
        assert_eq!(result.tool_calls[0].id, "call_1");
        assert_eq!(
            result.tool_calls[0].args(),
            Some(serde_json::json!({"city": "Paris"}))
        );
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.input_tokens, 3);
        assert_eq!(result.usage.output_tokens, 2);
        assert!(matches!(
            deltas.borrow().last(),
            Some(StreamDelta::Done { .. })
        ));
    }

    #[tokio::test]
    async fn llm_wire_gemini_mock_sse() {
        const SSE_GEMINI: &str = concat!(
            "data: {\"responseId\":\"g1\",\"modelVersion\":\"gemini-2.5-pro\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello \"}]}}]}\n\n",
            "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"get_weather\",\"args\":{\"city\":\"Paris\"}}} ]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":4,\"candidatesTokenCount\":2,\"thoughtsTokenCount\":1}}\n\n",
        );
        let (base, count, requests, server) = start_mock_capturing(|_| {
            http_response("200 OK", "content-type: text/event-stream\r\n", SSE_GEMINI)
        });
        let deltas: RefCell<Vec<StreamDelta>> = RefCell::new(Vec::new());
        let cancel = CancellationToken::new();
        let req = Request {
            model: "gemini-2.5-pro".to_owned(),
            system: None,
            messages: serde_json::json!([{"role": "user", "content": [{"type": "text", "text": "hi"}]}]),
            tools: std::sync::Arc::new(vec![super::ToolDef::new(
                "get_weather",
                "Get weather.",
                serde_json::json!({"type": "object", "properties": {"city": {"type": "string"}}}),
            )]),
            max_tokens: 256,
        };
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            stream_inner(
                &req,
                |d| deltas.borrow_mut().push(d),
                &cancel,
                &mock_opts_for(base, "gemini-2.5-pro", WireApi::Gemini, "gemini"),
            ),
        )
        .await
        .expect("no hang");
        server.abort();
        let result = result.expect("gemini mock stream ok");
        assert_eq!(count.load(Ordering::SeqCst), 1);
        let captured = requests.lock().expect("lock");
        assert_eq!(captured.len(), 1, "{captured:?}");
        assert!(
            captured[0].contains(":streamGenerateContent?alt=sse"),
            "gemini path: {}",
            captured[0]
        );
        assert!(
            captured[0].contains("gemini-2.5-pro"),
            "model in path/body: {}",
            captured[0]
        );
        assert!(
            captured[0].contains("get_weather"),
            "tool in body: {}",
            captured[0]
        );
        drop(captured);
        assert_eq!(result.text, "Hello ");
        assert_eq!(result.tool_calls.len(), 1, "{:?}", result.tool_calls);
        assert_eq!(result.tool_calls[0].name, "get_weather");
        assert_eq!(
            result.tool_calls[0].args(),
            Some(serde_json::json!({"city": "Paris"}))
        );
        assert_eq!(result.stop_reason.as_deref(), Some("tool_use"));
        assert_eq!(result.usage.input_tokens, 4);
        assert_eq!(result.usage.output_tokens, 3);
        assert!(matches!(
            deltas.borrow().last(),
            Some(StreamDelta::Done { .. })
        ));
    }
}
