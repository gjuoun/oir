//! Usage parsing helpers (OIR-67): normalize cache tokens out of input.
//!
//! `input_tokens` always excludes cache tokens. Anthropic reports cache
//! tokens separately; OpenAI-style and Gemini usage include cached tokens in
//! the prompt/input count, so the cached count is moved out and subtracted.

use serde_json::Value;

use crate::kernel::llm::Usage;

fn u64_field(value: &Value, key: &str) -> Option<u64> {
    value.get(key).and_then(Value::as_u64)
}

/// Anthropic: input_tokens already excludes cache tokens.
pub fn apply_anthropic(usage: &mut Usage, value: &Value) {
    if let Some(v) = u64_field(value, "input_tokens") {
        usage.input_tokens = v;
    }
    if let Some(v) = u64_field(value, "output_tokens") {
        usage.output_tokens = v;
    }
    if let Some(v) = u64_field(value, "cache_read_input_tokens") {
        usage.cache_read_tokens = v;
    }
    if let Some(v) = u64_field(value, "cache_creation_input_tokens") {
        usage.cache_write_tokens = v;
    }
}

/// OpenAI chat completions: prompt_tokens includes cached tokens.
pub fn apply_completions(usage: &mut Usage, value: &Value) {
    if let Some(v) = u64_field(value, "prompt_tokens") {
        usage.input_tokens = v;
    }
    if let Some(v) = u64_field(value, "input_tokens") {
        usage.input_tokens = v;
    }
    if let Some(v) = u64_field(value, "completion_tokens") {
        usage.output_tokens = v;
    }
    if let Some(v) = u64_field(value, "output_tokens") {
        usage.output_tokens = v;
    }
    let cached = value
        .get("prompt_tokens_details")
        .and_then(|d| u64_field(d, "cached_tokens"));
    if let Some(cached) = cached {
        usage.cache_read_tokens = cached;
        usage.input_tokens = usage.input_tokens.saturating_sub(cached);
    }
}

/// OpenAI Responses: input_tokens includes cached tokens.
pub fn apply_responses(usage: &mut Usage, value: &Value) {
    if let Some(v) = u64_field(value, "input_tokens") {
        usage.input_tokens = v;
    }
    if let Some(v) = u64_field(value, "output_tokens") {
        usage.output_tokens = v;
    }
    let cached = value
        .get("input_tokens_details")
        .and_then(|d| u64_field(d, "cached_tokens"));
    if let Some(cached) = cached {
        usage.cache_read_tokens = cached;
        usage.input_tokens = usage.input_tokens.saturating_sub(cached);
    }
}

/// Gemini: promptTokenCount includes cachedContentTokenCount.
pub fn apply_gemini(usage: &mut Usage, value: &Value) {
    let prompt = u64_field(value, "promptTokenCount").unwrap_or(0);
    let candidates = u64_field(value, "candidatesTokenCount").unwrap_or(0);
    let thoughts = u64_field(value, "thoughtsTokenCount").unwrap_or(0);
    let cached = u64_field(value, "cachedContentTokenCount").unwrap_or(0);
    usage.input_tokens = prompt.saturating_sub(cached);
    usage.output_tokens = candidates + thoughts;
    usage.cache_read_tokens = cached;
}

#[cfg(test)]
mod tests {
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

    #[test]
    fn wire_usage_cache_anthropic() {
        let mut p = AnthropicParser::new();
        p.handle(&ev(
            r#"{"type":"message_start","message":{"id":"m","usage":{"input_tokens":100,"output_tokens":1,"cache_read_input_tokens":40,"cache_creation_input_tokens":10}}}"#,
        ))
        .expect("start");
        p.handle(&ev(
            r#"{"type":"message_delta","usage":{"output_tokens":20}}"#,
        ))
        .expect("delta");
        let u = p.finish().expect("finish").usage;
        assert_eq!(u.input_tokens, 100);
        assert_eq!(u.output_tokens, 20);
        assert_eq!(u.cache_read_tokens, 40);
        assert_eq!(u.cache_write_tokens, 10);
    }

    #[test]
    fn wire_usage_cache_completions() {
        let mut p = CompletionsParser::new();
        p.handle(&ev(
            r#"{"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":20,"prompt_tokens_details":{"cached_tokens":40}}}"#,
        ))
        .expect("usage");
        let u = p.finish().expect("finish").usage;
        assert_eq!(u.input_tokens, 60, "cached tokens are moved out of input");
        assert_eq!(u.output_tokens, 20);
        assert_eq!(u.cache_read_tokens, 40);
        assert_eq!(u.cache_write_tokens, 0);
    }

    #[test]
    fn wire_usage_cache_responses() {
        let mut p = ResponsesParser::new();
        p.handle(&ev(
            r#"{"type":"response.completed","response":{"status":"completed","usage":{"input_tokens":100,"output_tokens":20,"input_tokens_details":{"cached_tokens":40}}}}"#,
        ))
        .expect("completed");
        let u = p.finish().expect("finish").usage;
        assert_eq!(u.input_tokens, 60, "cached tokens are moved out of input");
        assert_eq!(u.output_tokens, 20);
        assert_eq!(u.cache_read_tokens, 40);
    }

    #[test]
    fn wire_usage_cache_gemini() {
        let mut p = GeminiParser::new();
        p.handle(&ev(
            r#"{"usageMetadata":{"promptTokenCount":100,"candidatesTokenCount":20,"thoughtsTokenCount":5,"cachedContentTokenCount":40}}"#,
        ))
        .expect("usage");
        let u = p.finish().expect("finish").usage;
        assert_eq!(u.input_tokens, 60, "cached tokens are moved out of input");
        assert_eq!(u.output_tokens, 25);
        assert_eq!(u.cache_read_tokens, 40);
    }
}
