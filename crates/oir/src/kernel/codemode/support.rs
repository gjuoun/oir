use std::time::Instant;

use rquickjs::CaughtError;
use serde_json::json;
use tokio_util::sync::CancellationToken;

use crate::tools::ImageBlock;

/// Host-side state shared with the JS sandbox through `Rc<RefCell<..>>`;
/// the JS host functions are plain `Fn` closures holding clones.
#[derive(Default)]
pub(super) struct State {
    /// One entry per console.* call, already formatted.
    pub(super) logs: Vec<String>,
    /// `text(v)` arguments and the top-level return value, in order.
    pub(super) texts: Vec<String>,
    /// Images surfaced by returning or inspecting an image-bearing value.
    pub(super) images: Vec<ImageBlock>,
}

/// Push validated images from a JSON array of {"media_type","data"} (or
/// {"mimeType","data"}) onto the state; invalid entries are skipped.
pub(super) fn push_images(state: &mut State, payload: &str) {
    let Ok(serde_json::Value::Array(entries)) = serde_json::from_str(payload) else {
        return;
    };
    for entry in entries {
        let media_type = entry
            .get("media_type")
            .or_else(|| entry.get("mimeType"))
            .and_then(serde_json::Value::as_str);
        if let (Some(media_type), Some(data)) = (
            media_type,
            entry.get("data").and_then(serde_json::Value::as_str),
        ) {
            state.images.push(ImageBlock {
                media_type: media_type.to_owned(),
                data: data.to_owned(),
            });
        }
    }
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
  const validImages = (field) => {
    if (!Array.isArray(field)) return undefined;
    const valid = [];
    for (const entry of field) {
      if (typeof entry !== "object" || entry === null || Array.isArray(entry)) continue;
      const media_type = typeof entry.media_type === "string" ? entry.media_type : entry.mimeType;
      if (typeof media_type !== "string" || typeof entry.data !== "string") continue;
      valid.push({ media_type, data: entry.data });
    }
    return valid.length > 0 ? valid : undefined;
  };
  const recogniseImageBearer = (value) => {
    const isRecord = typeof value === "object" && value !== null && !Array.isArray(value);
    const field = Array.isArray(value) ? value : isRecord ? value.images : undefined;
    const images = validImages(field);
    if (images === undefined) return undefined;
    return { text: isRecord && typeof value.text === "string" ? value.text : "", images };
  };
  const surfaceImages = (bearer) => {
    __host_image(JSON.stringify(bearer.images));
    if (bearer.text !== "") globalThis.text(bearer.text);
  };
  globalThis.inspect = (value) => {
    const bearer = recogniseImageBearer(value);
    if (bearer !== undefined) surfaceImages(bearer);
  };
  globalThis.__surfaceReturn = (value) => {
    const bearer = recogniseImageBearer(value);
    if (bearer === undefined) return false;
    surfaceImages(bearer);
    return true;
  };
  globalThis.ALL_TOOLS = Object.freeze([]);
  const invoke = async (name, input) => {
    const res = JSON.parse(await __host_call(String(name), JSON.stringify(input ?? {})));
    if (res.error !== undefined) throw new Error(res.error);
    return res.images !== undefined ? { text: res.content, images: res.images } : res.content;
  };
  const invokeAgent = async (input) => {
    const res = JSON.parse(await __host_agent(JSON.stringify(input ?? {})));
    if (res.error !== undefined) throw new Error(res.error);
    return res.images !== undefined ? { text: res.content, images: res.images } : res.content;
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

/// The `ALL_TOOLS` payload: `{name, description}` for the reachable set.
pub(crate) fn all_tools_json(defs: &[crate::kernel::llm::ToolDef]) -> String {
    let list: Vec<serde_json::Value> = defs
        .iter()
        .map(|d| json!({ "name": d.name, "description": d.description }))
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
