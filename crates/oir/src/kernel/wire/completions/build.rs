//! OpenAI-compatible chat completions request builder.

use crate::kernel::catalog::{FastMode, ModelSpec};
use crate::kernel::config::PromptCache;
use crate::kernel::llm::Request;
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, WireRequest, fast_tier, first_line, resolve_effort,
    session_headers,
};

use super::emit::{self, Body};

/// Build POST {base_url}/chat/completions with stream=true and usage.
///
/// The body is written directly from the canonical messages (emit.rs) instead
/// of converting them to a Value tree and serializing that copy.
pub fn build_request(
    model: &ModelSpec,
    key: &str,
    req: &Request,
    opts: &WireOptions,
) -> Result<WireRequest, WireError> {
    let system = req.system.as_deref().filter(|s| !s.is_empty());
    let system_role = if model.caps.compat.supports_developer_role {
        "developer"
    } else {
        "system"
    };
    let (prompt_cache_key, prompt_cache_retention) =
        if opts.prompt_cache != PromptCache::Off && !opts.cache_key.is_empty() {
            let retention = (opts.prompt_cache == PromptCache::OneHour).then_some("24h");
            (Some(first_line(&opts.cache_key, 64)), retention)
        } else {
            (None, None)
        };
    let effort = if model.caps.reasoning && model.caps.compat.supports_reasoning_effort {
        Some(resolve_effort(model, &opts.effort)).filter(|e| !e.is_empty())
    } else {
        None
    };
    let service_tier =
        (opts.fast && model.caps.fast == FastMode::ServiceTier).then(|| fast_tier(model));
    let mut bytes = Vec::new();
    emit::write_body(
        &mut bytes,
        &req.messages,
        &Body {
            model: &model.id,
            max_tokens_field: model.caps.compat.max_tokens_field.as_str(),
            max_tokens: req.max_tokens,
            system_role,
            system,
            include_usage: model.caps.compat.supports_usage_in_streaming,
            prompt_cache_key,
            prompt_cache_retention,
            reasoning_effort: effort,
            service_tier,
            tools: req.tools.as_slice(),
        },
    );
    let mut headers = vec![
        ("content-type".to_owned(), "application/json".to_owned()),
        ("accept".to_owned(), "text/event-stream".to_owned()),
        ("authorization".to_owned(), format!("Bearer {key}")),
    ];
    headers.extend(session_headers(
        &model.caps.compat,
        WireKind::Completions,
        &opts.cache_key,
    ));
    Ok(WireRequest {
        url: format!("{}/chat/completions", model.base_url.trim_end_matches('/')),
        headers,
        body: bytes,
    })
}

pub fn map_finish_reason(finish_reason: &str) -> &'static str {
    match finish_reason {
        "tool_calls" | "function_call" => "tool_use",
        "length" => "max_tokens",
        "content_filter" => "refusal",
        _ => "end_turn",
    }
}
