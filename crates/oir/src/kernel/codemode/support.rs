use std::cell::RefCell;
use std::rc::Rc;
use std::time::Instant;

use rquickjs::CaughtError;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::tools::ToolOutput;

/// The caller's tool callback with its lifetime erased to `'static`
/// (see the SAFETY note in `execute`): JS host functions must look
/// `'static` to the higher-ranked `Ctx` rquickjs hands out.
pub(super) type ErasedCall = &'static mut dyn FnMut(&str, &serde_json::Value) -> ToolOutput;

/// Shared handle to one [`ErasedCall`]: the `Fn` host closures call
/// through the `RefCell`, which serializes them.
pub(super) type Bridge = Rc<RefCell<ErasedCall>>;

/// Host-side state shared with the JS sandbox through `Rc<RefCell<..>>`;
/// the JS host functions are plain `Fn` closures holding clones.
#[derive(Default)]
pub(super) struct State {
    /// One entry per console.* call, already formatted.
    pub(super) logs: Vec<String>,
    /// `text(v)` arguments and the top-level return value, in order.
    pub(super) texts: Vec<String>,
    /// Number of inner `tools.<name>` calls.
    pub(super) calls: usize,
}

/// JS prelude defining `fmt`, `console`, `text`, `ALL_TOOLS` and the `tools`
/// proxy (oi's codemode_prelude surface). `__TOOLS_JSON__` is replaced with
/// the serialized `tools::specs()` list before eval; ordinary
/// `tools.<name>(input)` calls dispatch synchronously through
/// `__host_call`, while `tools.agent(input)` and `tools.call("agent", input)`
/// go through the async `__host_agent` bridge and return a Promise.
pub(super) const PRELUDE: &str = r#"(function () {
  "use strict";
  const fmt = (a) => a.map((x) => {
    if (typeof x === "string") return x;
    try { return JSON.stringify(x); } catch { return String(x); }
  }).join(" ");
  const log = (...a) => __host_log(fmt(a));
  globalThis.console = Object.freeze({ log, info: log, warn: log, error: log, debug: log });
  globalThis.text = (v) => __host_text(fmt([v]));
  globalThis.ALL_TOOLS = Object.freeze(__TOOLS_JSON__);
  const invoke = async (name, input) => await __host_call(String(name), JSON.stringify(input ?? {}));
  const invokeAgent = async (input) => {
    const res = JSON.parse(await __host_agent(JSON.stringify(input ?? {})));
    if (res.error !== undefined) throw new Error(res.error);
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

/// The `ALL_TOOLS` payload: `{name, description}` for every registered tool.
pub(super) fn all_tools_json() -> String {
    let list: Vec<serde_json::Value> = crate::tools::specs()
        .into_iter()
        .map(|s| json!({ "name": s.name, "description": s.description }))
        .collect();
    serde_json::to_string(&list).unwrap_or_else(|_| "[]".to_owned())
}

/// oi's codemode output shape: log lines, then `→ `-prefixed text lines,
/// the no-output placeholder, and the tool-call/heap footer.
pub(super) fn format_output(
    logs: &[String],
    texts: &[String],
    calls: usize,
    heap_bytes: u64,
) -> String {
    let mut sections: Vec<String> = Vec::new();
    if !logs.is_empty() {
        sections.push(logs.join("\n"));
    }
    if !texts.is_empty() {
        let lines: Vec<String> = texts.iter().map(|t| format!("→ {t}")).collect();
        sections.push(lines.join("\n"));
    }
    let body = if sections.is_empty() {
        "(no output: use console.log or return a value)".to_owned()
    } else {
        sections.join("\n")
    };
    let plural = if calls == 1 { "" } else { "s" };
    format!(
        "{body}\n[codemode: {calls} tool call{plural}, heap {} KiB]",
        heap_bytes / 1024
    )
}

/// The expiry message for the host bridge's cancel/deadline checks.
pub(super) fn expired_message(
    cancel: &CancellationToken,
    deadline: Instant,
    timeout_ms: u64,
) -> String {
    if cancel.is_cancelled() {
        "cancelled".to_owned()
    } else if Instant::now() >= deadline {
        format!("timed out after {timeout_ms} ms")
    } else {
        "expired".to_owned()
    }
}
