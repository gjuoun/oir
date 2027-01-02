//! Session and turn statistics derived from the event tree.

use crate::kernel::wire::json::{sval, sval_opt};
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::kernel::store::{Event, HeadMark, Store};
use crate::kernel::types::kind;
use crate::tools::shell::is_job_query;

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
        if is_job_query(name, input) {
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
    /// Job list/status query calls (outer + inner).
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

    /// Delta since a [`Store::head_mark`] snapshot: incremental when the
    /// head path only grew, else a full snapshot diff against `before`.
    pub fn delta_since(store: &Store, sid: &str, mark: HeadMark, before: &Self) -> Self {
        match store.events_since_mark(sid, mark) {
            Ok(Some(events)) => Self::from_events(&events),
            _ => Self::of_session(store, sid).since(before),
        }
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
        if let Some(reason) = sval_opt(&value, "stop_reason") {
            *self.stop_reasons.entry(reason.to_owned()).or_default() += 1;
        }
        let Some(content) = value.get("content").and_then(Value::as_array) else {
            return;
        };
        for block in content {
            if sval_opt(block, "type") != Some("tool_use") {
                continue;
            }
            self.tool_calls += 1;
            let name = sval(block, "name");
            let input = block.get("input").cloned().unwrap_or(Value::Null);
            if is_job_query(name, &input) {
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
#[path = "../../tests/unit/kernel/stats_inline_tests.rs"]
mod tests;
