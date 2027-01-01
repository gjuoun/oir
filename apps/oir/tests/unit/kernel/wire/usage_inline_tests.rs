use crate::kernel::llm::Usage;
use crate::kernel::transport::SseEvent;
use crate::kernel::wire::anthropic::AnthropicParser;
use crate::kernel::wire::completions::CompletionsParser;
use crate::kernel::wire::gemini::GeminiParser;
use crate::kernel::wire::responses::ResponsesParser;
fn ev(data: &str) -> SseEvent {
    SseEvent {
        name: None,
        data: data.to_owned(),
    }
}
fn anthropic() -> Usage {
    let mut p = AnthropicParser::new();
    p.handle(&ev(
        r#"{"type":"message_start","message":{"id":"m","usage":{"input_tokens":100,"output_tokens":1,"cache_read_input_tokens":40,"cache_creation_input_tokens":10}}}"#,
    ))
    .expect("start");
    p.handle(&ev(
        r#"{"type":"message_delta","usage":{"output_tokens":20}}"#,
    ))
    .expect("delta");
    p.finish().expect("finish").usage
}
fn completions() -> Usage {
    let mut p = CompletionsParser::new();
    p.handle(&ev(
        r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":20,"prompt_tokens_details":{"cached_tokens":40}}}"#,
    ))
    .expect("usage");
    p.finish().expect("finish").usage
}
fn responses() -> Usage {
    let mut p = ResponsesParser::new();
    p.handle(&ev(
        r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":100,"output_tokens":20,"input_tokens_details":{"cached_tokens":40}}}}"#,
    ))
    .expect("completed");
    p.finish().expect("finish").usage
}
fn gemini() -> Usage {
    let mut p = GeminiParser::new();
    p.handle(&ev(
        r#"{"usageMetadata":{"promptTokenCount":100,"candidatesTokenCount":20,"thoughtsTokenCount":5,"cachedContentTokenCount":40}}"#,
    ))
    .expect("usage");
    p.finish().expect("finish").usage
}
type Case = (
    &'static str,
    fn() -> Usage,
    u64,
    u64,
    u64,
    Option<u64>,
    &'static str,
);
#[test]
fn wire_usage_cache_all_providers() {
    let __t2 = "cached tokens are moved out of input";
    let __t1 = "cached tokens are moved out of input";
    let __t0 = "cached tokens are moved out of input";
    let cases: [Case; 4] = [
        ("anthropic", anthropic, 100, 20, 40, Some(10), ""),
        ("completions", completions, 60, 20, 40, Some(0), __t2),
        ("responses", responses, 60, 20, 40, None, __t1),
        ("gemini", gemini, 60, 25, 40, None, __t0),
    ];
    for (case, run, input, output, read, write, note) in cases {
        let u = run();
        assert_eq!(u.input_tokens, input, "{case}: {note}");
        assert_eq!(u.output_tokens, output, "{case}");
        assert_eq!(u.cache_read_tokens, read, "{case}");
        if let Some(w) = write {
            assert_eq!(u.cache_write_tokens, w, "{case}");
        }
    }
}
