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

/// JS prelude defining `log` (XML output), frozen `api.get`/`api.search`
/// wrappers backed by host lookups, and the `tools` proxy.
/// Ordinary `tools.<name>(input)` calls await the async `__host_call` bridge
/// (a JSON envelope), while `tools.agent_prompt`/`agent_steer`/`agent_kill`
/// go through the async `__host_agent` bridge (with the tool name).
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
  const apiGetWrap = (...names) => __host_api_get(JSON.stringify(names.map((raw) => String(raw))));
  const apiSearchWrap = (query) => __host_api_search(String(query ?? ""));
  globalThis.api = Object.freeze({ get: apiGetWrap, search: apiSearchWrap });
  const invokeBridge = (hostName) => async (name, input) => {
    const res = JSON.parse(await globalThis[hostName](String(name), JSON.stringify(input ?? {})));
    if (res.error !== undefined) return `error: ${res.error}`;
    return res.content;
  };
  const invoke = invokeBridge("__host_call");
  const invokeAgent = invokeBridge("__host_agent");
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
