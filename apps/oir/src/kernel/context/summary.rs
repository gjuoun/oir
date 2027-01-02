use super::compaction::push_user_text;
use super::*;
use crate::NamedEnum;
use crate::kernel::retain::RetainCtx;
use crate::kernel::wire::json::{sval, sval_opt};

/// Token budget for the condensed transcript: the value the old fixed
/// compaction threshold produced (400,000 × 6/10, capped at 120,000).
const CONDENSED_TRANSCRIPT_BUDGET_TOKENS: i64 = 120_000;

/// The summary request. A cached request reuses the loop's system prompt,
/// tools and history with the instruction appended; a condensed one sends
/// a cut-down transcript instead.
pub fn compaction_request(
    path: &[Event],
    model: &str,
    mode: CompactMode,
    estimate: i64,
    cap: i64,
    system: &str,
    tools: std::sync::Arc<Vec<llm::ToolDef>>,
) -> llm::Request {
    compaction_request_with(path, model, mode, estimate, cap, system, tools, None)
}

#[allow(clippy::too_many_arguments)]
pub fn compaction_request_with(
    path: &[Event],
    model: &str,
    mode: CompactMode,
    _estimate: i64,
    cap: i64,
    system: &str,
    tools: std::sync::Arc<Vec<llm::ToolDef>>,
    retain: Option<&RetainCtx>,
) -> llm::Request {
    match mode {
        CompactMode::Cached => {
            let mut messages = agent::build_messages_with(path, retain);
            push_user_text(&mut messages, COMPACTION_PROMPT);
            llm::Request {
                model: model.to_owned(),
                system: Some(std::sync::Arc::from(system)),
                messages,
                tools,
                max_tokens: SUMMARY_MAX_TOKENS,
            }
        }
        CompactMode::Condensed => {
            let vis = visible(path);
            let prev = vis
                .compaction
                .and_then(|ci| serde_json::from_str::<Value>(&path[ci].payload).ok())
                .and_then(|v| sval_opt(&v, "summary").map(str::to_owned))
                .unwrap_or_default();
            let mut budget = CONDENSED_TRANSCRIPT_BUDGET_TOKENS;
            if cap > 0 {
                budget = budget.min(cap);
            }
            let events: Vec<Event> = path
                .iter()
                .enumerate()
                .filter(|(j, _)| *j >= vis.start && Some(*j) != vis.compaction)
                .map(|(_, ev)| ev.clone())
                .collect();
            let text = transcript(&events, &prev, budget);
            let body = format!("<transcript>\n{text}\n</transcript>\n\n{COMPACTION_PROMPT}");
            let messages = json!([{"role":"user","content":[{"type":"text","text":body}],}]);
            llm::Request {
                model: model.to_owned(),
                system: Some(std::sync::Arc::from(CONDENSED_SYSTEM)),
                messages,
                tools: std::sync::Arc::default(),
                max_tokens: SUMMARY_MAX_TOKENS,
            }
        }
    }
}

/// The text of a summary response, or None when it holds no summary. A
/// summary cut off by the output limit is kept, marked as cut.
pub fn summary_text(result: &llm::StreamResult) -> Option<String> {
    if result.text.trim().is_empty() {
        return None;
    }
    let mut out = result.text.clone();
    if result.stop_reason.as_deref() == Some("max_tokens") {
        out.push_str("\n[the summary was cut off here]");
    }
    Some(out)
}

/// The event body of a compaction.
pub fn compaction_payload(
    summary: &str,
    keep_from: Option<i64>,
    replaced_tokens: i64,
    mode: CompactMode,
    usage: Usage,
) -> String {
    json!({
        "summary":summary, "keep_from":keep_from, "replaced_tokens":replaced_tokens,
        "mode":mode.as_str(), "user_messages":[], "files":{"read":[],"modified":[]},
        "usage":{"input_tokens":usage.input_tokens,"output_tokens":usage.output_tokens,},
    })
    .to_string()
}

/// The message a compaction's summary is replayed as.
pub fn render_summary(payload: &str) -> String {
    let v = serde_json::from_str::<Value>(payload).unwrap_or_else(|_| json!({}));
    let summary = sval(&v, "summary").trim();
    let mut out = format!(
        "<conversation-summary>\nThe earlier part of this conversation was compacted. Summary:\n{summary}\n</conversation-summary>"
    );
    if let Some(msgs) = v.get("user_messages").and_then(Value::as_array)
        && !msgs.is_empty()
    {
        out.push_str("\n\n<earlier-user-messages>\nThe user's messages from the compacted part, verbatim, oldest first:");
        for m in msgs {
            if let Some(s) = m.as_str() {
                out.push_str(&format!("\n<message>\n{s}\n</message>"));
            }
        }
        out.push_str("\n</earlier-user-messages>");
    }
    let files = v.get("files");
    for (key, tag, label) in [
        ("modified", "files-modified", "Files changed so far"),
        ("read", "files-read", "Files read"),
    ] {
        let list = files.and_then(|f| f.get(key)).and_then(Value::as_array);
        if let Some(list) = list.filter(|list| !list.is_empty()) {
            out.push_str(&format!("\n\n<{tag}>\n{label}:"));
            for p in list {
                if let Some(s) = p.as_str() {
                    out.push_str(&format!("\n{s}"));
                }
            }
            out.push_str(&format!("\n</{tag}>"));
        }
    }
    out
}

/// Rebuild model messages after a compaction: the rendered summary user
/// message followed by `agent::build_messages` of the visible slice, merged
/// into the first message when it is already a user message.
pub fn replay_messages(path: &[Event], payload: &str) -> Value {
    replay_messages_with(path, payload, None)
}

pub fn replay_messages_with(path: &[Event], payload: &str, retain: Option<&RetainCtx>) -> Value {
    let vis = visible(path);
    let mut messages = agent::build_messages_with(&path[vis.start..], retain);
    let summary_block = json!({ "type": "text", "text": render_summary(payload) });
    let Some(arr) = messages.as_array_mut() else {
        return messages;
    };
    if let Some(first) = arr.first_mut()
        && sval_opt(first, "role") == Some("user")
    {
        if let Some(content) = first.get_mut("content").and_then(Value::as_array_mut) {
            content.insert(0, summary_block);
        } else {
            first["content"] = json!([summary_block]);
        }
        return messages;
    }
    arr.insert(0, json!({ "role": "user", "content": [summary_block] }));
    messages
}
