//! OpenAI-compatible chat completions request builder.

use crate::kernel::catalog::PromptCacheKeyMode;
use crate::kernel::catalog::{FastMode, ModelSpec};
use crate::kernel::config::CacheRetention;
use crate::kernel::llm::Request;
use crate::kernel::wire::{
    WireError, WireKind, WireOptions, WireRequest, fast_tier, first_line, long_cache_retention,
    resolve_effort, session_headers,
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
    let compat = &model.caps.compat;
    let prompt_cache_retention = long_cache_retention(opts.cache_retention, compat);
    let mode = compat.prompt_cache_key_mode;
    let send_key = opts.cache_retention != CacheRetention::None
        && !opts.cache_key.is_empty()
        && (mode == PromptCacheKeyMode::Enabled
            || (mode == PromptCacheKeyMode::Auto
                && (model.base_url.contains("api.openai.com")
                    || prompt_cache_retention.is_some())));
    let prompt_cache_key = send_key.then(|| first_line(&opts.cache_key, 64));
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
        opts.cache_retention,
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
