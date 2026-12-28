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

/// JS prelude defining `log` (XML output), an empty `ALL_TOOLS`, the
/// `api.get` / `api.search` lookup helpers and the `tools` proxy.
/// `execute` injects the reachable tool list before each script; ordinary
/// `tools.<name>(input)` calls await the async `__host_call` bridge (a JSON
/// envelope), while `tools.agent_prompt`/`agent_steer`/`agent_kill` go
/// through the async `__host_agent` bridge (with the tool name).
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
  const shortDesc = (d) => {
    const text = String(d ?? "").replace(/\s+/g, " ").trim();
    if (text === "") return "";
    let cut = text.length;
    for (let i = 0; i < text.length; i++) {
      const c = text[i];
      if (c === "." && (i + 1 === text.length || /\s/.test(text[i + 1]))) { cut = i; break; }
      if (c === ":" && /\s/.test(text[i + 1] ?? "")) { cut = i; break; }
      if (c === ";" && text[i - 1] === ")") { cut = i; break; }
    }
    let s = text.slice(0, cut).trim();
    if (s.endsWith(")")) {
      const open = s.lastIndexOf(" (");
      if (open >= 0) s = s.slice(0, open).trimEnd();
    }
    if (!/[.!?]$/.test(s)) s += ".";
    return s;
  };
  const editDistance = (a, b) => {
    const row = Array.from({ length: b.length + 1 }, (_, j) => j);
    for (let i = 1; i <= a.length; i++) {
      let prev = row[0];
      row[0] = i;
      for (let j = 1; j <= b.length; j++) {
        const tmp = row[j];
        row[j] = Math.min(row[j] + 1, row[j - 1] + 1, prev + (a[i - 1] === b[j - 1] ? 0 : 1));
        prev = tmp;
      }
    }
    return row[b.length];
  };
  const nearest = (name) => {
    const n = name.toLowerCase();
    const scored = globalThis.ALL_TOOLS.map((t) => {
      const lower = t.name.toLowerCase();
      let score = -editDistance(n, lower) * 10;
      if (lower.startsWith(n) || n.startsWith(lower)) score += 5;
      if (lower.includes(n)) score += 2;
      return { score, name: t.name };
    }).sort((a, b) => b.score - a.score || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    return scored.slice(0, 3).map((x) => x.name);
  };
  const apiGet = (...names) => {
    if (names.length === 0) return "api.get(name): pass one or more tool names";
    return names.map((raw) => {
      const name = String(raw);
      const tool = globalThis.ALL_TOOLS.find((t) => t.name === name);
      if (tool) {
        if (typeof tool.signature === "string" && tool.signature !== "") return tool.signature;
        return `/** ${shortDesc(tool.description)} */\n${tool.name}: (args: object) => Promise<string>;`;
      }
      const near = nearest(name);
      return near.length === 0 ? `unknown tool: ${name}` : `unknown tool: ${name} (closest: ${near.join(", ")})`;
    }).join("\n\n");
  };
  const apiSearch = (query) => {
    const q = String(query ?? "").trim();
    if (q === "") return 'api.search(prefixOrQuery): pass a tool-name prefix (e.g. "mcp__server") or keyword query';
    let matches;
    if (q.startsWith("mcp__")) {
      const prefix = q.endsWith("__") ? q : q + "__";
      matches = globalThis.ALL_TOOLS.filter((t) => t.name === q || t.name.startsWith(prefix));
    } else {
      const terms = q.toLowerCase().split(/\s+/).filter(Boolean);
      const scored = [];
      globalThis.ALL_TOOLS.forEach((t, idx) => {
        const name = t.name.toLowerCase();
        const desc = String(t.description ?? "").toLowerCase();
        let score = 0;
        for (const term of terms) {
          if (name === term) score += 8;
          else if (name.includes(term)) score += 4;
          if (desc.includes(term)) score += 1;
        }
        if (score > 0) scored.push({ score, idx, tool: t });
      });
      scored.sort((a, b) => b.score - a.score || a.idx - b.idx);
      matches = scored.map((x) => x.tool);
    }
    if (matches.length === 0) return `no tools match: ${q}`;
    return matches.map((t) => `${t.name} — ${shortDesc(t.description)}`).join("\n");
  };
  globalThis.api = Object.freeze({ get: apiGet, search: apiSearch });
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

/// The `ALL_TOOLS` payload: `{name, description, input_schema, signature}`
/// for the reachable set. `signature` is the tool's rendered declaration
/// (jsdoc + `name: (args: {...}) => Promise<string>;`), reused by `api.get`.
/// Keys are emitted in sorted order (description, input_schema, name,
/// signature) and schemas are serialized in place instead of being cloned
/// into a Value tree first.
pub(crate) fn all_tools_json(defs: &[crate::kernel::llm::ToolDef]) -> String {
    use super::tool_line;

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
        out.push_str(",\"signature\":");
        out.push_str(&quoted(&tool_line(def)));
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
