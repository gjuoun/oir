//! Incremental message building (W-3, OIR-138): a per-turn cache of the
//! already-built message prefix so each step only parses/appends the new
//! events instead of rebuilding the whole history.
//!
//! Validity is by event identity, not by position: production event ids
//! are unique and the head path is a root-to-leaf chain, so matching the
//! boundary event id (plus the first id) proves the supplied path extends
//! the cached prefix; if it does not (branch, rewind, compaction rewrite)
//! the cache is dropped and rebuilt. Events without ids (unit-test
//! fixtures) fall back to a full fingerprint (id + parent + kind + payload)
//! comparison over the prefix.
//! The cached state is pre-flush: pending tool_use ids stay pending, so a
//! later tool_result can still resolve them; the synthetic-error flush for
//! still-pending ids happens only on the snapshot handed to the caller.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use serde_json::{Value, json};

use crate::kernel::store::Event;
use crate::kernel::types::kind;

fn parse(payload: &str) -> Option<Value> {
    serde_json::from_str(payload).ok()
}

fn push_msg(msgs: &mut Vec<Value>, role: &str, mut blocks: Vec<Value>) {
    if blocks.is_empty() {
        return;
    }
    if let Some(last) = msgs.last_mut()
        && last.get("role").and_then(Value::as_str) == Some(role)
        && let Some(existing) = last.get_mut("content").and_then(Value::as_array_mut)
    {
        existing.append(&mut blocks);
        return;
    }
    msgs.push(json!({ "role": role, "content": blocks }));
}

fn tool_result_block(id: &str, content: &str, is_error: bool, images: &[Value]) -> Value {
    let mut blk = json!({
        "type": "tool_result",
        "tool_use_id": id,
        "content": content,
    });
    if !images.is_empty() {
        blk["images"] = json!(images);
    }
    if is_error {
        blk["is_error"] = json!(true);
    }
    blk
}

fn user_blocks(v: &Value) -> Vec<Value> {
    let mut blocks = Vec::new();
    if let Some(text) = v.get("text").and_then(Value::as_str)
        && !text.is_empty()
    {
        blocks.push(json!({ "type": "text", "text": text }));
    }
    if let Some(extra) = v.get("blocks").and_then(Value::as_array) {
        blocks.extend(extra.iter().cloned());
    }
    blocks
}

/// Pre-flush builder state for a processed event prefix.
#[derive(Default)]
struct Builder {
    msgs: Vec<Value>,
    pending: Vec<String>,
}

impl Builder {
    fn apply(&mut self, ev: &Event) {
        match ev.kind.as_str() {
            kind::USER | kind::STEER | kind::CONTEXT => {
                let Some(v) = parse(&ev.payload) else {
                    return;
                };
                push_msg(&mut self.msgs, "user", user_blocks(&v));
            }
            kind::ASSISTANT => {
                let Some(v) = parse(&ev.payload) else {
                    return;
                };
                if v.get("stop_reason").and_then(Value::as_str) == Some("refusal") {
                    return;
                }
                let Some(content) = v.get("content").and_then(Value::as_array) else {
                    return;
                };
                if content.is_empty() {
                    return;
                }
                for blk in content {
                    if blk.get("type").and_then(Value::as_str) == Some("tool_use")
                        && let Some(id) = blk.get("id").and_then(Value::as_str)
                    {
                        self.pending.push(id.to_owned());
                    }
                }
                push_msg(&mut self.msgs, "assistant", content.clone());
            }
            kind::PEER_REPORT => {
                let Some(v) = parse(&ev.payload) else {
                    return;
                };
                let job_id = v.get("job_id").and_then(Value::as_str).unwrap_or("");
                let body = json!({
                    "status": v.get("status").cloned().unwrap_or(Value::Null),
                    "report": v.get("report").cloned().unwrap_or(Value::Null),
                    "transcript_path": v.get("transcript_path").cloned().unwrap_or(Value::Null),
                    "usage": v.get("usage").cloned().unwrap_or(Value::Null),
                });
                // Escape angle brackets so peer output cannot close the
                // <peer-result> tag early.
                let body = body
                    .to_string()
                    .replace('<', "\\u003c")
                    .replace('>', "\\u003e");
                let job_id = job_id
                    .replace('<', "\\u003c")
                    .replace('>', "\\u003e")
                    .replace('"', "\\u0022");
                let text = format!("<peer-result job-id=\"{job_id}\">\n{body}\n</peer-result>");
                push_msg(
                    &mut self.msgs,
                    "user",
                    vec![json!({ "type": "text", "text": text })],
                );
            }
            kind::AGENT_REPORT => {
                let Some(v) = parse(&ev.payload) else {
                    return;
                };
                let preset = v
                    .get("preset")
                    .or_else(|| v.get("agent"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let status = v.get("status").and_then(Value::as_str).unwrap_or("");
                let job_id = v
                    .get("job_id")
                    .or_else(|| v.get("agent_id"))
                    .or_else(|| v.get("child"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let report = v.get("report").and_then(Value::as_str).unwrap_or("");
                let footer = v.get("footer").and_then(Value::as_str).unwrap_or("");
                let path = v.get("path").and_then(Value::as_str).unwrap_or("");
                let mut text =
                    format!("[subagent job {preset} \u{00b7} {status} \u{00b7} job_id {job_id}]");
                if !path.is_empty() {
                    text.push_str(&format!("\nreport: {path}"));
                }
                text.push('\n');
                text.push_str(report);
                if !footer.is_empty() {
                    text.push('\n');
                    text.push_str(footer);
                }
                push_msg(
                    &mut self.msgs,
                    "user",
                    vec![json!({ "type": "text", "text": text })],
                );
            }
            kind::TOOL_RESULT => {
                let Some(v) = parse(&ev.payload) else {
                    return;
                };
                let Some(id) = v.get("tool_use_id").and_then(Value::as_str) else {
                    return;
                };
                let Some(pos) = self.pending.iter().position(|p| p == id) else {
                    return; // orphaned result (rewound past its tool_use)
                };
                self.pending.remove(pos);
                let content = v.get("content").and_then(Value::as_str).unwrap_or("");
                let is_error = v.get("is_error").and_then(Value::as_bool).unwrap_or(false);
                let images = v
                    .get("images")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                push_msg(
                    &mut self.msgs,
                    "user",
                    vec![tool_result_block(id, content, is_error, &images)],
                );
            }
            _ => {}
        }
    }

    /// Owned message array for the caller, with unanswered tool_use ids
    /// flushed as synthetic error results (the cache itself keeps them
    /// pending for possible later resolution).
    fn snapshot(&self) -> Value {
        let mut msgs = self.msgs.clone();
        if !self.pending.is_empty() {
            let blocks: Vec<Value> = self
                .pending
                .iter()
                .map(|id| {
                    tool_result_block(
                        id,
                        "no result was recorded for this call (interrupted)",
                        true,
                        &[],
                    )
                })
                .collect();
            push_msg(&mut msgs, "user", blocks);
        }
        Value::Array(msgs)
    }
}

fn fingerprint(ev: &Event) -> u64 {
    let mut hasher = DefaultHasher::new();
    ev.id.hash(&mut hasher);
    ev.parent_id.hash(&mut hasher);
    ev.kind.hash(&mut hasher);
    ev.payload.hash(&mut hasher);
    hasher.finish()
}

/// Rebuild Anthropic-shaped messages from a root-to-leaf event path.
pub fn build_messages(events: &[Event]) -> Value {
    let mut builder = Builder::default();
    for ev in events {
        builder.apply(ev);
    }
    builder.snapshot()
}

/// Per-turn incremental cache: feed it each step's head path; it parses and
/// appends only the events past the cached prefix and returns the same
/// value [build_messages] would. A path that does not extend the cached
/// prefix (branch/rewind/compaction) rebuilds from scratch.
#[derive(Default)]
pub struct MessageCache {
    builder: Builder,
    fingerprints: Vec<u64>,
    first_id: String,
    last_id: String,
}

impl MessageCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn build(&mut self, events: &[Event]) -> Value {
        if !self.prefix_matches(events) {
            self.builder = Builder::default();
            self.fingerprints.clear();
            self.first_id.clear();
            self.last_id.clear();
        }
        for ev in &events[self.fingerprints.len()..] {
            if self.fingerprints.is_empty() {
                self.first_id.clone_from(&ev.id);
            }
            self.fingerprints.push(fingerprint(ev));
            self.last_id.clone_from(&ev.id);
            self.builder.apply(ev);
        }
        self.builder.snapshot()
    }

    fn prefix_matches(&self, events: &[Event]) -> bool {
        if events.len() < self.fingerprints.len() {
            return false;
        }
        if self.fingerprints.is_empty() {
            return true;
        }
        let boundary = &events[self.fingerprints.len() - 1];
        if !boundary.id.is_empty() {
            return boundary.id == self.last_id && events[0].id == self.first_id;
        }
        self.fingerprints
            .iter()
            .zip(events)
            .all(|(fp, ev)| *fp == fingerprint(ev))
    }
}
