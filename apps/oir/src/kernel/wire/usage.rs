//! Usage parsing helpers (OIR-67): normalize cache tokens out of input.
//!
//! `input_tokens` always excludes cache tokens. Anthropic reports cache
//! tokens separately; OpenAI-style and Gemini usage include cached tokens in
//! the prompt/input count, so the cached count is moved out and subtracted.

use serde_json::Value;

use crate::kernel::llm::Usage;
use crate::kernel::wire::json::nval;

fn assign(slot: &mut u64, value: &Value, key: &str) {
    if let Some(v) = value.get(key).and_then(Value::as_u64) {
        *slot = v;
    }
}

/// Move the cached-token count out of the input count (OpenAI details shape).
fn apply_cached(usage: &mut Usage, value: &Value, details_key: &str) {
    if let Some(cached) = value
        .get(details_key)
        .and_then(|d| d.get("cached_tokens"))
        .and_then(Value::as_u64)
    {
        usage.cache_read_tokens = cached;
        usage.input_tokens = usage.input_tokens.saturating_sub(cached);
    }
}

/// Anthropic: input_tokens already excludes cache tokens.
pub fn apply_anthropic(usage: &mut Usage, value: &Value) {
    assign(&mut usage.input_tokens, value, "input_tokens");
    assign(&mut usage.output_tokens, value, "output_tokens");
    assign(
        &mut usage.cache_read_tokens,
        value,
        "cache_read_input_tokens",
    );
    assign(
        &mut usage.cache_write_tokens,
        value,
        "cache_creation_input_tokens",
    );
}

/// OpenAI chat completions: prompt_tokens includes cached tokens.
pub fn apply_completions(usage: &mut Usage, value: &Value) {
    assign(&mut usage.input_tokens, value, "prompt_tokens");
    assign(&mut usage.input_tokens, value, "input_tokens");
    assign(&mut usage.output_tokens, value, "completion_tokens");
    assign(&mut usage.output_tokens, value, "output_tokens");
    apply_cached(usage, value, "prompt_tokens_details");
}

/// OpenAI Responses: input_tokens includes cached tokens.
pub fn apply_responses(usage: &mut Usage, value: &Value) {
    assign(&mut usage.input_tokens, value, "input_tokens");
    assign(&mut usage.output_tokens, value, "output_tokens");
    apply_cached(usage, value, "input_tokens_details");
}

/// Gemini: promptTokenCount includes cachedContentTokenCount.
pub fn apply_gemini(usage: &mut Usage, value: &Value) {
    let cached = nval(value, "cachedContentTokenCount");
    usage.input_tokens = nval(value, "promptTokenCount").saturating_sub(cached);
    usage.output_tokens = nval(value, "candidatesTokenCount") + nval(value, "thoughtsTokenCount");
    usage.cache_read_tokens = cached;
}

#[cfg(test)]
#[path = "../../../tests/unit/kernel/wire/usage_inline_tests.rs"]
mod tests;
