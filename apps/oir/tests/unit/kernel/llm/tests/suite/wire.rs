use crate::kernel::llm::ToolDef;
mod suite {
    use super::super::{http_response, mock_opts_for, start_mock_capturing};
    use crate::kernel::catalog::WireApi;
    use crate::kernel::llm::stream::stream_inner;
    use crate::kernel::llm::{Request, StreamDelta};
    use std::cell::RefCell;
    use std::sync::atomic::Ordering;
    use tokio_util::sync::CancellationToken;
    const SSE_RESPONSES: &str = concat!(
        "data: {\"type\":\"response.created\",\"response\":{\"id\":\"resp_1\",\"model\":\"gpt-5\",\"status\":\"in_progress\"}}\n\n",
        "data: {\"type\":\"response.output_text.delta\",\"output_index\":0,\"delta\":\"Hello \"}\n\n",
        "data: {\"type\":\"response.output_item.added\",\"output_index\":1,\"item\":{\"type\":\"function_call\",\"call_id\":\"call_1\",\"name\":\"get_weather\",\"arguments\":\"\"}}\n\n",
        "data: {\"type\":\"response.function_call_arguments.delta\",\"output_index\":1,\"delta\":\"{\\\"city\\\": \\\"Paris\\\"}\"}\n\n",
        "data: {\"type\":\"response.completed\",\"response\":{\"status\":\"completed\",\"usage\":{\"input_tokens\":3,\"output_tokens\":2}}}\n\n",
    );
    const SSE_GEMINI: &str = concat!(
        "data: {\"responseId\":\"g1\",\"modelVersion\":\"gemini-2.5-pro\",\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"Hello \"}]}}]}\n\n",
        "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"get_weather\",\"args\":{\"city\":\"Paris\"}}} ]},\"finishReason\":\"STOP\"}],\"usageMetadata\":{\"promptTokenCount\":4,\"candidatesTokenCount\":2,\"thoughtsTokenCount\":1}}\n\n",
    );
    struct WireCase {
        name: &'static str,
        model: &'static str,
        wire: WireApi,
        secret: &'static str,
        sse: &'static str,
        path_needle: &'static str,
        call_id: Option<&'static str>,
        input_tokens: u64,
        output_tokens: u64,
    }
    macro_rules! wire_cases {
        ($( $name:expr, $model:expr, $wire:expr, $secret:expr, $sse:expr, $path:expr, $call:expr, $in:expr, $out:expr );+ $(;)?) => {
            vec![$( WireCase { name: $name, model: $model, wire: $wire, secret: $secret, sse: $sse, path_needle: $path, call_id: $call, input_tokens: $in, output_tokens: $out } ),+]
        };
    }
    #[tokio::test]
    async fn llm_wire_mock_sse_cases() {
        let cases = wire_cases! {
            "responses", "gpt-5", WireApi::Responses, "openai", SSE_RESPONSES, "/v1/responses", Some("call_1"), 3, 2;
            "gemini", "gemini-2.5-pro", WireApi::Gemini, "gemini", SSE_GEMINI, ":streamGenerateContent?alt=sse", None, 4, 3
        };
        for case in cases {
            let sse = case.sse;
            let (base, count, requests, server) = start_mock_capturing(move |_| {
                http_response("200 OK", "content-type: text/event-stream\r\n", sse)
            });
            let deltas: RefCell<Vec<StreamDelta>> = RefCell::new(Vec::new());
            let req = Request {
                model: case.model.to_owned(),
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
                    &CancellationToken::new(),
                    &mock_opts_for(&base, case.model, case.wire, case.secret),
                ),
            )
            .await
            .expect("no hang");
            server.abort();
            let result = result.expect("wire mock stream ok");
            let name = case.name;
            assert_eq!(count.load(Ordering::SeqCst), 1, "{name}");
            {
                let captured = requests.lock().expect("lock");
                assert_eq!(captured.len(), 1, "{name}: {captured:?}");
                for needle in [case.path_needle, case.model, "get_weather"] {
                    let __a = captured[0].contains(needle);
                    assert!(__a, "{name} missing {needle}: {}", captured[0]);
                }
            }
            assert_eq!(result.text, "Hello ", "{name}");
            let __a = result.tool_calls.len();
            assert_eq!(__a, 1, "{name}: {:?}", result.tool_calls);
            assert_eq!(result.tool_calls[0].name, "get_weather", "{name}");
            if let Some(call_id) = case.call_id {
                assert_eq!(result.tool_calls[0].id, call_id, "{name}");
            }
            let __a = result.tool_calls[0].args();
            assert_eq!(__a, Some(serde_json::json!({"city": "Paris"})), "{name}");
            assert_eq!(result.stop_reason.as_deref(), Some("tool_use"), "{name}");
            assert_eq!(result.usage.input_tokens, case.input_tokens, "{name}");
            assert_eq!(result.usage.output_tokens, case.output_tokens, "{name}");
            let __a = matches!(deltas.borrow().last(), Some(StreamDelta::Done { .. }));
            assert!(__a, "{name}");
        }
    }
}
