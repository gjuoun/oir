use std::cell::RefCell;
use std::rc::Rc;

use super::agent_host::AgentHost;
use super::agent_slots::AgentSlots;
use super::setup::tokens;
use super::turn_subagent::PreparedAgent;
use super::*;
use crate::kernel::stats::InnerStats;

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

/// Appends one retry event when a model request needed retries.
pub(super) fn append_retries(store: &mut Store, sid: &str, retries: u32) -> Result<(), TurnError> {
    if retries == 0 {
        return Ok(());
    }
    store.append(
        sid,
        kind::RETRY,
        &json!({ "retries": retries }).to_string(),
        AppendOptions::default(),
    )?;
    Ok(())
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

#[cfg(test)]
thread_local! {
    /// Counts `request_bytes` calls on the current thread (perf proof, C-1).
    static REQUEST_BYTES_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Test-only: `request_bytes` calls on this thread so far.
#[cfg(test)]
pub(super) fn request_bytes_calls() -> usize {
    REQUEST_BYTES_CALLS.with(std::cell::Cell::get)
}

pub(super) fn request_bytes(req: &Request) -> usize {
    #[cfg(test)]
    REQUEST_BYTES_CALLS.with(|c| c.set(c.get() + 1));
    let mut n =
        req.model.len() + req.system.as_ref().map_or(0, |s| s.len()) + value_bytes(&req.messages);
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
    system: &str,
    tools: Arc<Vec<ToolDef>>,
    opts: &StreamOptions,
    cancel: &CancellationToken,
) -> Result<Option<Usage>, TurnError> {
    loop {
        let events = store.head_path(sid)?;
        let vis = context::visible(&events);
        let req =
            context::compaction_request(&events, model, mode, estimate, cap, system, tools.clone());
        let result = match stream_with(&req, |_delta| {}, cancel, opts).await {
            Ok(result) if result.overflow && mode == context::CompactMode::Cached => {
                mode = context::CompactMode::Condensed;
                cap = context::tokens_of_bytes(request_bytes(&req)) / 2;
                continue;
            }
            Ok(result) => {
                append_retries(store, sid, result.retries)?;
                result
            }
            Err(err) if err.overflow() && mode == context::CompactMode::Cached => {
                mode = context::CompactMode::Condensed;
                cap = context::tokens_of_bytes(request_bytes(&req)) / 2;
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

/// Execute one codemode tool_use: run
/// the script with every inner tools.<name> call dispatched through
/// dispatch::execute_tool_use (ordinary tools) or AgentHost (agent tools)
/// Only this outer tool_result is
/// persisted; inner calls stay inside the script.
#[allow(clippy::too_many_arguments)]
pub(super) async fn codemode_result(
    store: &Store,
    sid: &str,
    id: &str,
    input: &Value,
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
        stats: InnerStats::default(),
    };
    let Some(code) = input
        .get("code")
        .and_then(Value::as_str)
        .filter(|code| !code.trim().is_empty())
    else {
        return error("codemode input requires a non-empty string `code`".to_owned());
    };
    let inner_stats = Rc::new(RefCell::new(InnerStats::default()));
    let ctx_owned = tool_ctx.clone();
    let hooks_owned = params.hooks.clone();
    let cancel_owned = cancel.clone();
    let mcp_owned = setup.mcp.clone();
    let opts_owned = opts.clone();
    let params_owned = params.clone();
    let hook_stats = Rc::clone(&inner_stats);
    let call_tool: codemode::ToolHook = Rc::new(move |name: &str, input: &Value| {
        let tool_ctx = ctx_owned.clone();
        let hooks = hooks_owned.clone();
        let cancel = cancel_owned.clone();
        let mcp = mcp_owned.clone();
        let opts = opts_owned.clone();
        let params = params_owned.clone();
        let stats = Rc::clone(&hook_stats);
        let name = name.to_owned();
        let input = input.clone();
        Box::pin(async move {
            if name == "codemode" {
                return ToolOutput::err("codemode cannot call itself");
            }
            stats.borrow_mut().record_call(&name, &input);
            if name != "process"
                && let Some(sid) = tool_ctx.session.as_deref()
            {
                crate::tools::shell::record_tool_call(sid, false);
            }
            let inner = if mcp::is_mcp_tool_name(&name) {
                dispatch::execute_mcp_tool_use(
                    "__codemode_inner__",
                    &name,
                    &input,
                    mcp.as_ref(),
                    &tool_ctx,
                )
                .await
            } else {
                dispatch::execute_tool_use(
                    "__codemode_inner__",
                    &name,
                    &input,
                    &tool_ctx,
                    &hooks,
                    &cancel,
                )
                .await
            };
            // media_read answers through a fresh model request owned by
            // the turn loop (OIR-108); the data half stays in tools.
            let out = if name == "media_read" {
                media_read::answer(inner, &input, &params, &opts, &cancel).await
            } else {
                ToolOutput {
                    content: inner.content,
                    is_error: inner.is_error,
                    change: None,
                    images: inner.images,
                }
            };
            if out.is_error {
                stats.borrow_mut().record_error();
            }
            out
        })
    });
    let host = AgentHost::new(store, sid, id, params, tool_ctx, setup, cancel, slots);
    let host_hook = host.hook();
    let agent_stats = Rc::clone(&inner_stats);
    let agent_hook: codemode::AgentHook = Rc::new(move |name: &str, input: &Value| {
        agent_stats.borrow_mut().record_call(name, input);
        let future = host_hook(name, input);
        let done_stats = Rc::clone(&agent_stats);
        Box::pin(async move {
            let out = future.await;
            if out.is_error {
                done_stats.borrow_mut().record_error();
            }
            out
        })
    });
    let tools_json = codemode::all_tools_json(&setup.reachable_defs());
    let session = tool_ctx.session.as_deref().unwrap_or("default");
    let out = codemode::execute(
        code,
        session,
        &tools_json,
        limits,
        cancel,
        call_tool,
        agent_hook,
    )
    .await;
    // The outer codemode result is a tool output too: a script that logs
    // several large reads must spill like any other tool over MAX_OUTPUT
    // instead of dumping the whole log into the next request uncached.
    let out = crate::tools::spill_if_needed(
        "codemode",
        ToolOutput {
            content: out.content,
            is_error: out.is_error,
            change: None,
            images: out.images,
        },
        tool_ctx,
    );
    // Background children started inside the script join the parent turn's
    // queue and are drained (and reported) at the next step boundary.
    pending_background.extend(host.take_background());
    let stats = *inner_stats.borrow();
    dispatch::ToolResultPayload {
        tool_use_id: id.to_owned(),
        name: "codemode".to_owned(),
        content: out.content,
        is_error: out.is_error,
        images: out.images,
        stats,
    }
}
