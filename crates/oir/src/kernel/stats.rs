//! Session and turn statistics derived from the event tree.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::store::{Event, Store};
use crate::kernel::types::kind;

/// Inner tool counters captured while one codemode script runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct InnerStats {
    #[serde(default)]
    pub tool_calls: u64,
    #[serde(default)]
    pub tool_errors: u64,
    #[serde(default)]
    pub poll_calls: u64,
}

impl InnerStats {
    /// True when no inner call was recorded (keeps tool_result payloads lean).
    pub fn is_zero(&self) -> bool {
        self.tool_calls == 0 && self.tool_errors == 0 && self.poll_calls == 0
    }

    /// Records one inner tools.<name>(input) invocation.
    pub fn record_call(&mut self, name: &str, input: &Value) {
        self.tool_calls += 1;
        if name == "process"
            && matches!(
                input.get("action").and_then(Value::as_str),
                Some("status" | "list")
            )
        {
            self.poll_calls += 1;
        }
    }

    /// Records one inner tool invocation that returned an error.
    pub fn record_error(&mut self) {
        self.tool_errors += 1;
    }
}

/// Counters derived from a root-to-leaf event path.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionStats {
    /// Outer (top-level) tool_use blocks across assistant events.
    #[serde(default)]
    pub tool_calls: u64,
    /// Outer tool_result events flagged is_error.
    #[serde(default)]
    pub tool_errors: u64,
    /// Codemode inner tools.<name> calls (recorded on the outer payload).
    #[serde(default)]
    pub inner_tool_calls: u64,
    /// Codemode inner calls that returned an error.
    #[serde(default)]
    pub inner_tool_errors: u64,
    /// process status/list calls (outer + inner).
    #[serde(default)]
    pub poll_calls: u64,
    /// Model request retries recorded as retry events.
    #[serde(default)]
    pub retries: u64,
    /// Assistant events (model steps).
    #[serde(default)]
    pub steps: u64,
    /// Assistant stop_reason counts (e.g. tool_use / end_turn / max_tokens).
    #[serde(default)]
    pub stop_reasons: BTreeMap<String, u64>,
}

impl SessionStats {
    /// Recomputes counters from a root-to-leaf event path.
    pub fn from_events(events: &[Event]) -> Self {
        let mut stats = Self::default();
        for ev in events {
            match ev.kind.as_str() {
                kind::ASSISTANT => stats.count_assistant(&ev.payload),
                kind::TOOL_RESULT => stats.count_tool_result(&ev.payload),
                kind::RETRY => stats.count_retry(&ev.payload),
                _ => {}
            }
        }
        stats
    }

    /// Counter snapshot for one session's current head path.
    pub fn of_session(store: &Store, sid: &str) -> Self {
        store
            .head_path(sid)
            .map_or_default(|events| Self::from_events(&events))
    }

    /// Counters for events appended after an earlier snapshot (one turn).
    #[must_use]
    pub fn since(&self, before: &Self) -> Self {
        let mut stop_reasons = BTreeMap::new();
        for (reason, count) in &self.stop_reasons {
            let delta = count.saturating_sub(before.stop_reasons.get(reason).copied().unwrap_or(0));
            if delta > 0 {
                stop_reasons.insert(reason.clone(), delta);
            }
        }
        Self {
            tool_calls: self.tool_calls.saturating_sub(before.tool_calls),
            tool_errors: self.tool_errors.saturating_sub(before.tool_errors),
            inner_tool_calls: self
                .inner_tool_calls
                .saturating_sub(before.inner_tool_calls),
            inner_tool_errors: self
                .inner_tool_errors
                .saturating_sub(before.inner_tool_errors),
            poll_calls: self.poll_calls.saturating_sub(before.poll_calls),
            retries: self.retries.saturating_sub(before.retries),
            steps: self.steps.saturating_sub(before.steps),
            stop_reasons,
        }
    }

    fn count_assistant(&mut self, payload: &str) {
        self.steps += 1;
        let Ok(value) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        if let Some(reason) = value.get("stop_reason").and_then(Value::as_str) {
            *self.stop_reasons.entry(reason.to_owned()).or_default() += 1;
        }
        let Some(content) = value.get("content").and_then(Value::as_array) else {
            return;
        };
        for block in content {
            if block.get("type").and_then(Value::as_str) != Some("tool_use") {
                continue;
            }
            self.tool_calls += 1;
            let name = block
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if name == "process"
                && matches!(
                    block
                        .get("input")
                        .and_then(|input| input.get("action"))
                        .and_then(Value::as_str),
                    Some("status" | "list")
                )
            {
                self.poll_calls += 1;
            }
        }
    }

    fn count_tool_result(&mut self, payload: &str) {
        let Ok(value) = serde_json::from_str::<Value>(payload) else {
            return;
        };
        if value.get("is_error").and_then(Value::as_bool) == Some(true) {
            self.tool_errors += 1;
        }
        if let Some(inner) = value.get("stats")
            && let Ok(inner) = serde_json::from_value::<InnerStats>(inner.clone())
        {
            self.inner_tool_calls += inner.tool_calls;
            self.inner_tool_errors += inner.tool_errors;
            self.poll_calls += inner.poll_calls;
        }
    }

    fn count_retry(&mut self, payload: &str) {
        let retries = serde_json::from_str::<Value>(payload)
            .ok()
            .and_then(|value| value.get("retries").and_then(Value::as_u64))
            .unwrap_or(1);
        self.retries += retries;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: &str, payload: &str) -> Event {
        Event {
            id: String::new(),
            parent_id: String::new(),
            session_id: String::new(),
            ts_ns: 0,
            kind: kind.to_owned(),
            plugin_id: String::new(),
            tokens_in: 0,
            tokens_out: 0,
            tainted: false,
            payload: payload.to_owned(),
        }
    }

    #[test]
    fn stats_derive_from_events() {
        let assistant = r#"{"content":[{"type":"tool_use","id":"c1","name":"codemode","input":{}},{"type":"tool_use","id":"c2","name":"process","input":{"action":"status"}}],"stop_reason":"tool_use"}"#;
        let result = r#"{"tool_use_id":"c1","content":"ok","is_error":false,"stats":{"tool_calls":3,"tool_errors":1,"poll_calls":2}}"#;
        let err = r#"{"tool_use_id":"c2","content":"bad","is_error":true}"#;
        let events = vec![
            ev(kind::ASSISTANT, assistant),
            ev(kind::TOOL_RESULT, result),
            ev(kind::TOOL_RESULT, err),
            ev(kind::RETRY, r#"{"retries":2}"#),
            ev(
                kind::ASSISTANT,
                r#"{"content":[],"stop_reason":"end_turn"}"#,
            ),
        ];
        let stats = SessionStats::from_events(&events);
        assert_eq!(stats.steps, 2);
        assert_eq!(stats.tool_calls, 2);
        assert_eq!(stats.tool_errors, 1);
        assert_eq!(stats.inner_tool_calls, 3);
        assert_eq!(stats.inner_tool_errors, 1);
        assert_eq!(stats.poll_calls, 3);
        assert_eq!(stats.retries, 2);
        assert_eq!(stats.stop_reasons.get("tool_use"), Some(&1));
        assert_eq!(stats.stop_reasons.get("end_turn"), Some(&1));

        let before = SessionStats::from_events(&events[..2]);
        let delta = stats.since(&before);
        assert_eq!(delta.steps, 1);
        assert_eq!(delta.tool_errors, 1);
        assert_eq!(delta.retries, 2);
        assert_eq!(delta.stop_reasons.get("end_turn"), Some(&1));
        assert!(!delta.stop_reasons.contains_key("tool_use"));
    }

    #[test]
    fn inner_stats_record_call_marks_polls() {
        let mut inner = InnerStats::default();
        inner.record_call("process", &serde_json::json!({"action":"status"}));
        inner.record_call("process", &serde_json::json!({"action":"list"}));
        inner.record_call("process", &serde_json::json!({"action":"kill"}));
        inner.record_call("read", &serde_json::json!({"path":"a"}));
        inner.record_error();
        assert_eq!(inner.tool_calls, 4);
        assert_eq!(inner.poll_calls, 2);
        assert_eq!(inner.tool_errors, 1);
        assert!(!inner.is_zero());
    }
}
