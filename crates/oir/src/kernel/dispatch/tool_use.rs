use super::*;

/// The store-ready result of one dispatched tool call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolResultPayload {
    pub tool_use_id: String,
    pub name: String,
    pub content: String,
    pub is_error: bool,
    /// Images the tool returned (a read of an image file); empty results
    /// serialize without an "images" key so old events still load.
    pub images: Vec<ImageBlock>,
}

impl ToolResultPayload {
    /// Serialize to the tool_result event payload shape:
    /// {"tool_use_id","name","content","is_error"} plus
    /// "images":[{"media_type","data"}] when the tool returned images.
    pub fn to_payload_json(&self) -> String {
        let mut payload = json!({
            "tool_use_id": self.tool_use_id,
            "name": self.name,
            "content": self.content,
            "is_error": self.is_error,
        });
        if !self.images.is_empty() {
            payload["images"] = json!(
                self.images
                    .iter()
                    .map(|b| json!({ "media_type": b.media_type, "data": b.data }))
                    .collect::<Vec<_>>()
            );
        }
        payload.to_string()
    }

    pub(super) fn error(id: &str, name: &str, content: String) -> Self {
        Self {
            tool_use_id: id.to_owned(),
            name: name.to_owned(),
            content,
            is_error: true,
            images: Vec::new(),
        }
    }
}

fn decision_label(d: Decision) -> &'static str {
    match d {
        Decision::Allow => "allow",
        Decision::Deny => "deny",
        Decision::Ask => "ask",
        Decision::Review => "review",
    }
}

/// Standard error payload for a non-Allow verdict (reused by the
/// turn loop agent branch, which gates Meta calls itself).
pub fn verdict_error_payload(id: &str, name: &str, verdict: &Verdict) -> ToolResultPayload {
    let detail = if !verdict.reason.is_empty() {
        verdict.reason.clone()
    } else if !verdict.summary.is_empty() {
        verdict.summary.clone()
    } else {
        "no reason given".to_owned()
    };
    ToolResultPayload::error(
        id,
        name,
        format!(
            "tool call blocked by the permission gate ({label}): {detail}",
            label = decision_label(verdict.decision)
        ),
    )
}

/// Resolve -> before_tool hooks -> gate -> execute -> after_tool hooks.
/// Never panics on bad input: unknown tools and gate refusals come back as
/// error payloads. Hook notices are dropped here (the turn path surfaces
/// its own); a before_tool deny returns "blocked by hook policy" without
/// consulting the gate or running the tool.
#[allow(clippy::too_many_arguments)]
pub async fn execute_tool_use(
    id: &str,
    name: &str,
    input: &Value,
    gate: &GateCtx,
    ctx: &ToolCtx,
    hook_specs: &[HookSpec],
    cancel: &CancellationToken,
) -> ToolResultPayload {
    let specs = tools::specs();
    let Some(spec) = specs.iter().find(|s| s.name == name) else {
        let available: Vec<&str> = specs.iter().map(|s| s.name).collect();
        return ToolResultPayload::error(
            id,
            name,
            format!(
                "unknown tool '{}'; available: {}",
                name,
                available.join(", ")
            ),
        );
    };
    let session_id = ctx.session.as_deref().unwrap_or("");
    let hook_ctx = HookCtx {
        cwd: &ctx.cwd,
        session_id,
        cancel,
        mode: gate.mode,
        rules: &gate.rules,
    };
    let mut effective_input = input.clone();
    if hooks::any(hook_specs, HookEvent::BeforeTool) {
        let payload = json!({
            "event": "before_tool",
            "name": name,
            "input": effective_input,
            "session_id": session_id,
        });
        let out =
            hooks::run_hooks(hook_specs, HookEvent::BeforeTool, &payload, name, &hook_ctx).await;
        if let Some(why) = out.get_str("deny") {
            return ToolResultPayload::error(id, name, format!("blocked by hook policy: {why}"));
        }
        if let Some(rewritten) = out.get_input() {
            effective_input = rewritten.clone();
        }
    }
    let verdict = gate::check(gate, spec.class, name, &effective_input);
    match verdict.decision {
        Decision::Allow => {
            let out = tools::execute(name, &effective_input, ctx).await;
            let mut content = out.content;
            let is_error = out.is_error;
            if hooks::any(hook_specs, HookEvent::AfterTool) {
                let payload = json!({
                    "event": "after_tool",
                    "name": name,
                    "input": effective_input,
                    "content": hooks::truncate_middle(&content, 64 << 10),
                    "is_error": is_error,
                    "session_id": session_id,
                });
                let out =
                    hooks::run_hooks(hook_specs, HookEvent::AfterTool, &payload, name, &hook_ctx)
                        .await;
                if let Some(replacement) = out.get_str("content") {
                    content = replacement.to_owned();
                }
                if let Some(add) = out.get_str("append") {
                    content = format!("{content}\n[after_tool hook]\n{add}");
                }
            }
            ToolResultPayload {
                tool_use_id: id.to_owned(),
                name: name.to_owned(),
                content,
                is_error,
                images: out.images,
            }
        }
        decision => {
            if matches!(decision, Decision::Ask | Decision::Review) {
                let message = if verdict.summary.is_empty() {
                    verdict.reason.as_str()
                } else {
                    verdict.summary.as_str()
                };
                let _ = hooks::notify(hook_specs, "approval", message, &hook_ctx).await;
            }
            verdict_error_payload(id, name, &verdict)
        }
    }
}
