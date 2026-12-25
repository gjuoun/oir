use super::agent_host::AgentHost;
use super::agent_slots::AgentSlots;
use super::setup::tokens;
use super::turn_subagent::PreparedAgent;
use super::*;

pub(super) fn overflow_error(err: &LlmError) -> TurnError {
    let message = format!(
        "{err} (the conversation still does not fit after compacting: rewind, or start a new session)"
    );
    TurnError::Llm(LlmError::Provider {
        message,
        retryable: false,
        overflow: true,
        cutoff: false,
        status: None,
    })
}

/// Approximate serialized size of a JSON value without allocating the
/// serialized string (OIR-73: request_bytes runs per step; escaping is
/// ignored, this only feeds the overflow-cap heuristic).
fn value_bytes(v: &Value) -> usize {
    match v {
        Value::Null => 4,
        Value::Bool(b) => usize::from(*b) + 4,
        Value::Number(n) => n.to_string().len(),
        Value::String(s) => s.len() + 2,
        Value::Array(a) => 2 + a.len() + a.iter().map(value_bytes).sum::<usize>(),
        Value::Object(o) => {
            2 + o.len()
                + o.iter()
                    .map(|(k, val)| k.len() + 3 + value_bytes(val))
                    .sum::<usize>()
        }
    }
}

pub(super) fn request_bytes(req: &Request) -> usize {
    let mut n =
        req.model.len() + req.system.as_ref().map_or(0, String::len) + value_bytes(&req.messages);
    for tool in req.tools.iter() {
        n += tool.name.len() + tool.description.len() + value_bytes(&tool.input_schema);
    }
    n
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn compact(
    store: &mut Store,
    sid: &str,
    model: &str,
    mut mode: context::CompactMode,
    estimate: i64,
    keep_budget: i64,
    mut cap: i64,
    opts: &StreamOptions,
    cancel: &CancellationToken,
) -> Result<Option<Usage>, TurnError> {
    loop {
        let events = store.head_path(sid)?;
        let vis = context::visible(&events);
        let req = context::compaction_request(&events, model, mode, estimate, cap);
        let req_bytes = request_bytes(&req);
        let result = match stream_with(req, |_delta| {}, cancel, opts).await {
            Ok(result) if result.overflow && mode == context::CompactMode::Cached => {
                mode = context::CompactMode::Condensed;
                cap = context::tokens_of_bytes(req_bytes) / 2;
                continue;
            }
            Ok(result) => result,
            Err(err) if err.overflow() && mode == context::CompactMode::Cached => {
                mode = context::CompactMode::Condensed;
                cap = context::tokens_of_bytes(req_bytes) / 2;
                continue;
            }
            Err(_) => return Ok(None),
        };
        if result.overflow {
            return Ok(None);
        }
        let Some(summary) = context::summary_text(&result) else {
            return Ok(None);
        };
        let cut = context::choose_cut(&events, vis.start, keep_budget);
        let keep_from = events.get(cut).map_or("", |ev| ev.id.as_str());
        let payload =
            context::compaction_payload(&summary, keep_from, estimate, mode, result.usage);
        let usage = result.usage;
        store.append(
            sid,
            kind::COMPACTION,
            &payload,
            AppendOptions {
                tokens_in: tokens(usage.input_tokens),
                tokens_out: tokens(usage.output_tokens),
                ..Default::default()
            },
        )?;
        return Ok(Some(usage));
    }
}

/// Gate-decision label for error payloads (same wording as dispatch).
fn decision_label(d: Decision) -> &'static str {
    match d {
        Decision::Allow => "allow",
        Decision::Deny => "deny",
        Decision::Ask => "ask",
        Decision::Review => "review",
    }
}

/// Execute one codemode tool_use: gate the outer Meta call here, then run
/// the script with every inner tools.<name> call dispatched through
/// dispatch::execute_tool_use (ordinary tools) or AgentHost (tools.agent)
/// so each one passes the gate on its own. Only this outer tool_result is
/// persisted; inner calls stay inside the script.
#[allow(clippy::too_many_arguments)]
pub(super) async fn codemode_result(
    store: &Store,
    sid: &str,
    id: &str,
    input: &Value,
    gate: &GateCtx,
    tool_ctx: &ToolCtx,
    params: &TurnParams,
    setup: &TurnSetup,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    pending_background: &mut Vec<PreparedAgent>,
    slots: &AgentSlots,
    limits: &codemode::Limits,
) -> dispatch::ToolResultPayload {
    let error = |content: String| dispatch::ToolResultPayload {
        tool_use_id: id.to_owned(),
        name: "codemode".to_owned(),
        content,
        is_error: true,
        images: Vec::new(),
    };
    let Some(code) = input
        .get("code")
        .and_then(Value::as_str)
        .filter(|code| !code.trim().is_empty())
    else {
        return error("codemode input requires a non-empty string `code`".to_owned());
    };
    let verdict = gate::check(gate, ToolClass::Meta, "codemode", input);
    if verdict.decision != Decision::Allow {
        let detail = if !verdict.reason.is_empty() {
            verdict.reason
        } else if !verdict.summary.is_empty() {
            verdict.summary
        } else {
            "no reason given".to_owned()
        };
        return error(format!(
            "tool call blocked by the permission gate ({}): {detail}",
            decision_label(verdict.decision)
        ));
    }
    let gate_owned = gate.clone();
    let ctx_owned = tool_ctx.clone();
    let hooks_owned = params.hooks.clone();
    let cancel_owned = cancel.clone();
    let call_tool: codemode::ToolHook = std::rc::Rc::new(move |name: &str, input: &Value| {
        let gate = gate_owned.clone();
        let tool_ctx = ctx_owned.clone();
        let hooks = hooks_owned.clone();
        let cancel = cancel_owned.clone();
        let name = name.to_owned();
        let input = input.clone();
        Box::pin(async move {
            if name == "codemode" {
                return ToolOutput::err("codemode cannot call itself");
            }
            let inner = dispatch::execute_tool_use(
                "__codemode_inner__",
                &name,
                &input,
                &gate,
                &tool_ctx,
                &hooks,
                &cancel,
            )
            .await;
            ToolOutput {
                content: inner.content,
                is_error: inner.is_error,
                change: None,
                images: Vec::new(),
            }
        })
    });
    let host = AgentHost::new(
        store, sid, id, params, gate, tool_ctx, setup, opts, cancel, slots,
    );
    let out = codemode::execute(code, limits, cancel, call_tool, host.hook()).await;
    // Background children started inside the script join the parent turn's
    // queue and are drained (and reported) at the next step boundary.
    pending_background.extend(host.take_background());
    dispatch::ToolResultPayload {
        tool_use_id: id.to_owned(),
        name: "codemode".to_owned(),
        content: out.content,
        is_error: out.is_error,
        images: Vec::new(),
    }
}
