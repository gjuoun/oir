//! Peer session helpers split from session.rs for the 300-line gate:
//! harness config-option application, transcript appends, report and
//! usage extraction.

use std::io::Write as _;
use std::path::Path;

use serde_json::{Value, json};

use super::acp::AcpConn;
use super::session::PeerTurnOutcome;
use super::template::PeerTemplate;

/// Apply template model/effort/mode per the harness's advertised
/// configOptions: present configIds go through set_config_option;
/// a model without a model configId goes through set_model (agy);
/// absent effort/mode configIds are not invented. Harnesses differ
/// in the option identifier field (`configId`, or kiro v3's `id`) and
/// in the effort option name (`effort`, or kiro's `effortLevel`); both
/// shapes are recognised, and the name that matched is sent back.
pub(super) async fn apply_settings(
    conn: &AcpConn,
    session_id: &str,
    template: &PeerTemplate,
    config_options: &Value,
) -> Result<(), String> {
    // kiro exposes effortLevel only after switching to a model that
    // supports it, returning the new full configOptions from
    // session/set_config_option; keep the live snapshot updated.
    let mut current = config_options.clone();
    for (kind, candidates, value) in [
        ("model", &["model"][..], &template.model),
        ("effort", &["effort", "effortLevel"][..], &template.effort),
        ("mode", &["mode"][..], &template.mode),
    ] {
        let Some(value) = value else { continue };
        if let Some(config_id) = candidates.iter().find(|c| config_present(&current, c)) {
            let response = conn
                .request(
                    "session/set_config_option",
                    json!({ "sessionId": session_id, "configId": config_id, "value": value }),
                )
                .await?;
            if let Some(options) = response.get("configOptions").and_then(Value::as_array) {
                current = Value::Array(options.clone());
            }
        } else if kind == "model" {
            conn.request(
                "session/set_model",
                json!({ "sessionId": session_id, "modelId": value }),
            )
            .await?;
        }
    }
    Ok(())
}

/// True when `options` advertises `config_id`; kiro v3 uses `id` and
/// some frames set `configId: null`, so fall back to `id` unless
/// `configId` is a string.
pub(super) fn config_present(options: &Value, config_id: &str) -> bool {
    options.as_array().is_some_and(|opts| {
        opts.iter().any(|o| {
            o.get("configId")
                .and_then(Value::as_str)
                .or_else(|| o.get("id").and_then(Value::as_str))
                == Some(config_id)
        })
    })
}

pub(super) fn append_transcript(path: &Path, updates: &[Value]) {
    if updates.is_empty() {
        return;
    }
    let Some(mut file) = super::job::open_private_append(path) else {
        return;
    };
    for update in updates {
        if let Ok(line) = serde_json::to_string(update) {
            let _ = writeln!(file, "{line}");
        }
    }
}

pub(super) fn extract_report(updates: &[Value]) -> String {
    let mut report = String::new();
    for frame in updates {
        let update = &frame["params"]["update"];
        if update.get("sessionUpdate").and_then(Value::as_str) == Some("agent_message_chunk")
            && let Some(text) = update["content"]["text"].as_str()
        {
            report.push_str(text);
        }
    }
    report
}

fn usage_field(usage: &Value, keys: &[&str]) -> i64 {
    keys.iter()
        .find_map(|k| usage.get(k).and_then(Value::as_i64))
        .map_or(0, |v| v.max(0))
}

/// Normalize server usage (result.usage, else the last usage_update)
/// into the external ledger shape carried in peer payloads.
pub(super) fn normalize_usage(result: &Value, updates: &[Value]) -> Value {
    let from_update = updates.iter().rev().find_map(|frame| {
        let update = &frame["params"]["update"];
        (update.get("sessionUpdate").and_then(Value::as_str) == Some("usage_update"))
            .then(|| update.get("usage").cloned())
            .flatten()
    });
    let raw = result
        .get("usage")
        .cloned()
        .or(from_update)
        .unwrap_or_else(|| json!({}));
    json!({
        "input_tokens": usage_field(&raw, &["inputTokens", "input_tokens", "promptTokens", "prompt_tokens"]),
        "output_tokens": usage_field(&raw, &["outputTokens", "output_tokens", "completionTokens", "completion_tokens"]),
        "cache_read_tokens": usage_field(&raw, &["cacheReadTokens", "cache_read_tokens", "cacheReadInputTokens"]),
        "cache_write_tokens": usage_field(&raw, &["cacheWriteTokens", "cache_write_tokens", "cacheCreationInputTokens"]),
        "external": true,
        "raw": raw,
    })
}

/// Settled outcome for a turn cancelled before or during the round.
pub(super) fn cancelled_outcome(path: &Path) -> PeerTurnOutcome {
    PeerTurnOutcome {
        status: "cancelled".to_owned(),
        report: String::new(),
        usage: normalize_usage(&json!({}), &[]),
        stop_reason: "cancelled".to_owned(),
        transcript_path: path.to_path_buf(),
    }
}
