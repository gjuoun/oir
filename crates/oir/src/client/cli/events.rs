//! JSON output lines for the CLI (result + stream-json events).

use serde_json::{Value, json};

use crate::kernel::cost::CostBreakdown;
use crate::kernel::llm::Usage;
use crate::kernel::turn::TurnEvent;

/// Result metadata: model id, display name, and computed cost.
pub(super) struct ResultMeta<'a> {
    pub model: &'a str,
    pub model_name: &'a str,
    pub cost: CostBreakdown,
}

fn usage_json(usage: &Usage) -> Value {
    json!({
        "input_tokens": usage.input_tokens,
        "output_tokens": usage.output_tokens,
        "cache_read_tokens": usage.cache_read_tokens,
        "cache_write_tokens": usage.cache_write_tokens,
    })
}

#[allow(clippy::too_many_arguments)]
pub(super) fn result_json_line(
    session_id: &str,
    meta: &ResultMeta<'_>,
    stop_reason: Option<&str>,
    is_error: bool,
    error: Option<&str>,
    result: &str,
    steps: usize,
    usage: &Usage,
) -> String {
    json!({
        "type": "result",
        "session_id": session_id,
        "model": meta.model,
        "model_name": meta.model_name,
        "stop_reason": stop_reason,
        "is_error": is_error,
        "error": error,
        "result": result,
        "steps": steps,
        "usage": usage_json(usage),
        "cost": {
            "input": meta.cost.input,
            "output": meta.cost.output,
            "cacheRead": meta.cost.cache_read,
            "cacheWrite": meta.cost.cache_write,
            "total": meta.cost.total,
        },
    })
    .to_string()
}

pub(super) fn stream_event_line(session_id: &str, event: &TurnEvent) -> String {
    match event {
        TurnEvent::TextDelta(text) => json!({
            "type": "text_delta",
            "session_id": session_id,
            "text": text,
        })
        .to_string(),
        TurnEvent::ToolCall { id, name, input } => json!({
            "type": "tool_call",
            "session_id": session_id,
            "id": id,
            "name": name,
            "input": input,
        })
        .to_string(),
        TurnEvent::ToolResult {
            id,
            name,
            content,
            is_error,
        } => json!({
            "type": "tool_result",
            "session_id": session_id,
            "id": id,
            "name": name,
            "content": content,
            "is_error": is_error,
        })
        .to_string(),
        TurnEvent::TurnEnd {
            stop_reason,
            steps,
            usage,
        } => json!({
            "type": "turn_end",
            "session_id": session_id,
            "stop_reason": stop_reason,
            "steps": steps,
            "usage": usage_json(usage),
        })
        .to_string(),
    }
}
