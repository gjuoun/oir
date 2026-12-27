use std::time::Instant;

use rquickjs::CaughtError;
use tokio_util::sync::CancellationToken;

/// Host-side state shared with the JS sandbox through `Rc<RefCell<..>>`;
/// the JS host functions are plain `Fn` closures holding clones.
#[derive(Default)]
pub(super) struct State {
    /// One entry per console.* call, already formatted.
    pub(super) logs: Vec<String>,
    /// `log(..)` output and the top-level return value, in order.
    pub(super) texts: Vec<String>,
}

/// JS prelude defining `log` (XML output), an empty `ALL_TOOLS` and
/// the `tools` proxy. `execute` injects the
/// reachable tool list before each script; ordinary `tools.<name>(input)`
/// calls await the async `__host_call` bridge (a JSON envelope), while
/// `tools.agent_prompt`/`agent_steer`/`agent_kill` go through the async
/// `__host_agent` bridge (with the tool name).
pub(super) const PRELUDE: &str = r#"(function () {
  "use strict";
  const fmt = (a) => a.map((x) => {
    if (typeof x === "string") return x;
    try { return JSON.stringify(x); } catch { return String(x); }
  }).join(" ");
  const clog = (...a) => __host_log(fmt(a));
  globalThis.console = Object.freeze({ log: clog, info: clog, warn: clog, error: clog, debug: clog });
  const esc = (s) => String(s).replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
  const tag = (k) => {
    let n = String(k).replace(/[^A-Za-z0-9_.-]/g, "_");
    if (n === "") n = "_";
    if (/^[0-9.-]/.test(n)) n = "_" + n;
    return n;
  };
  const xml = (v) => {
    if (v === null || v === undefined) return "";
    if (Array.isArray(v)) return v.map((x) => node("item", x)).join("");
    if (typeof v === "object") return Object.entries(v).map(([k, x]) => node(tag(k), x)).join("");
    return esc(v);
  };
  const node = (name, v) => {
    const inner = xml(v);
    return inner === "" ? `<${name}/>` : `<${name}>${inner}</${name}>`;
  };
  globalThis.log = (...values) => __host_text(values.map((v) => {
    if (v !== null && typeof v === "object" && !Array.isArray(v)) {
      const inner = Object.entries(v).map(([k, x]) => node(tag(k), x)).join("\n");
      return inner === "" ? "<log/>" : `<log>\n${inner}\n</log>`;
    }
    return node("log", v);
  }).join("\n"));
  globalThis.ALL_TOOLS = Object.freeze([]);
  const invoke = async (name, input) => {
    const res = JSON.parse(await __host_call(String(name), JSON.stringify(input ?? {})));
    if (res.error !== undefined) return `error: ${res.error}`;
    return res.content;
  };
  const invokeAgent = async (name, input) => {
    const res = JSON.parse(await __host_agent(String(name), JSON.stringify(input ?? {})));
    if (res.error !== undefined) return `error: ${res.error}`;
    return res.content;
  };
  globalThis.tools = new Proxy(Object.create(null), {
    get: (_, name) => {
      if (typeof name !== "string" || name === "then") return undefined;
      return (name === "agent_prompt" || name === "agent_steer" || name === "agent_kill" || name === "agent" || name === "peer_prompt" || name === "peer_steer" || name === "peer_kill") ? (input) => invokeAgent(name, input) : (input) => invoke(name, input);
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
/// Keys are emitted in sorted order (description, input_schema, name) to
/// match the serde_json Map serialization this replaced, and schemas are
/// serialized in place instead of being cloned into a Value tree first.
pub(crate) fn all_tools_json(defs: &[crate::kernel::llm::ToolDef]) -> String {
    fn quoted(s: &str) -> String {
        serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_owned())
    }
    let mut out = String::from("[");
    let mut first = true;
    for def in defs.iter().filter(|d| d.name != "codemode") {
        if !first {
            out.push(',');
        }
        first = false;
        out.push_str("{\"description\":");
        out.push_str(&quoted(&def.description));
        out.push_str(",\"input_schema\":");
        out.push_str(
            &serde_json::to_string(&def.input_schema).unwrap_or_else(|_| "null".to_owned()),
        );
        out.push_str(",\"name\":");
        out.push_str(&quoted(&def.name));
        out.push('}');
    }
    out.push(']');
    out
}

/// Codemode output: the `log(..)` XML blocks joined, then any console
/// lines as plain text, or the no-output placeholder when nothing was logged.
pub(super) fn format_output(logs: &[String], texts: &[String]) -> String {
    let mut sections: Vec<String> = Vec::new();
    if !texts.is_empty() {
        sections.push(texts.join("\n"));
    }
    if !logs.is_empty() {
        sections.push(logs.join("\n"));
    }
    if sections.is_empty() {
        "(no output: use log(...) to show results)".to_owned()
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
