use std::time::Instant;

use rquickjs::CaughtError;
use serde_json::json;
use tokio_util::sync::CancellationToken;

/// Host-side state shared with the JS sandbox through `Rc<RefCell<..>>`;
/// the JS host functions are plain `Fn` closures holding clones.
#[derive(Default)]
pub(super) struct State {
    /// One entry per console.* call, already formatted.
    pub(super) logs: Vec<String>,
    /// `text(v)` arguments and the top-level return value, in order.
    pub(super) texts: Vec<String>,
}

/// JS prelude defining `fmt`, `console`, `text`, an empty `ALL_TOOLS` and
/// the `tools` proxy (oi's codemode_prelude surface). `execute` injects the
/// reachable tool list before each script; ordinary `tools.<name>(input)`
/// calls await the async `__host_call` bridge (a JSON envelope), while
/// `tools.agent(input)` and `tools.call("agent", input)` go through the
/// async `__host_agent` bridge.
pub(super) const PRELUDE: &str = r#"(function () {
  "use strict";
  const fmt = (a) => a.map((x) => {
    if (typeof x === "string") return x;
    try { return JSON.stringify(x); } catch { return String(x); }
  }).join(" ");
  const log = (...a) => __host_log(fmt(a));
  globalThis.console = Object.freeze({ log, info: log, warn: log, error: log, debug: log });
  globalThis.text = (v) => __host_text(fmt([v]));
  globalThis.ALL_TOOLS = Object.freeze([]);
  const invoke = async (name, input) => {
    const res = JSON.parse(await __host_call(String(name), JSON.stringify(input ?? {})));
    if (res.error !== undefined) return `error: ${res.error}`;
    return res.content;
  };
  const invokeAgent = async (input) => {
    const res = JSON.parse(await __host_agent(JSON.stringify(input ?? {})));
    if (res.error !== undefined) return `error: ${res.error}`;
    return res.content;
  };
  globalThis.tools = new Proxy(Object.create(null), {
    get: (_, name) => {
      if (name === "call") return (tool, input) => tool === "agent" ? invokeAgent(input) : invoke(tool, input);
      if (typeof name !== "string" || name === "then") return undefined;
      return name === "agent" ? (input) => invokeAgent(input) : (input) => invoke(name, input);
    },
  });
})();
"#;

/// Turn a `CaughtError` into the `name: message` string oi surfaces.
pub(super) fn caught_message(err: CaughtError<'_>) -> String {
    match err {
        CaughtError::Exception(ex) => {
            let name: Option<String> = ex.as_object().get("name").ok();
            let msg = ex.message().unwrap_or_default();
            match name {
                Some(name) => format!("{name}: {msg}"),
                None => format!("Error: {msg}"),
            }
        }
        CaughtError::Value(v) => format!("value: {v:?}"),
        CaughtError::Error(e) => format!("error: {e}"),
    }
}

/// The `ALL_TOOLS` payload: `{name, description, input_schema}` for the reachable set.
pub(crate) fn all_tools_json(defs: &[crate::kernel::llm::ToolDef]) -> String {
    let list: Vec<serde_json::Value> = defs
        .iter()
        .filter(|d| d.name != "codemode")
        .map(|d| json!({ "name": d.name, "description": d.description, "input_schema": d.input_schema }))
        .collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_owned())
}

/// oi's codemode output shape: log lines, then `→ `-prefixed text lines,
/// and the no-output placeholder.
pub(super) fn format_output(logs: &[String], texts: &[String]) -> String {
    let mut sections: Vec<String> = Vec::new();
    if !logs.is_empty() {
        sections.push(logs.join("\n"));
    }
    if !texts.is_empty() {
        let lines: Vec<String> = texts.iter().map(|t| format!("→ {t}")).collect();
        sections.push(lines.join("\n"));
    }
    if sections.is_empty() {
        "(no output: use console.log or return a value)".to_owned()
    } else {
        sections.join("\n")
    }
}

/// The expiry message for the host bridge's cancel/deadline checks.
pub(super) fn expired_message(
    cancel: &CancellationToken,
    deadline: Option<Instant>,
    timeout_ms: Option<u64>,
) -> String {
    if cancel.is_cancelled() {
        "cancelled".to_owned()
    } else if deadline.is_some_and(|d| Instant::now() >= d) {
        format!("timed out after {} ms", timeout_ms.unwrap_or_default())
    } else {
        "expired".to_owned()
    }
}
