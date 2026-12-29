use std::cell::RefCell;
use std::rc::Rc;

use super::agent_host::AgentHost;
use super::setup::tokens;
use super::*;
use crate::kernel::stats::InnerStats;

pub(super) use super::compact_bytes::request_bytes;
#[cfg(test)]
pub(super) use super::compact_bytes::request_bytes_calls;

type InnerCall = (String, Value, bool);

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
        let compact_opts = opts.for_compact_mode(mode == context::CompactMode::Condensed);
        let result = match stream_with(&req, |_delta| {}, cancel, &compact_opts).await {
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

/// Execute one codemode tool_use and dispatch its inner tools.<name> calls.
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
    limits: &codemode::Limits,
    on_event: &mut dyn FnMut(TurnEvent),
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
    let allowed_owned = setup.allowed_tools.clone();
    let store_owned = store.clone();
    let sid_owned = sid.to_owned();
    let opts_owned = opts.clone();
    let params_owned = params.clone();
    let hook_stats = Rc::clone(&inner_stats);
    // Inner calls recorded at start (is_error backfilled), emitted before outer ToolResult.
    let inner_events: Rc<RefCell<Vec<InnerCall>>> = Rc::new(RefCell::new(Vec::new()));
    let emit_events = setup.emit_events;
    let tool_events = Rc::clone(&inner_events);
    let call_tool: codemode::ToolHook = Rc::new(move |name: &str, input: &Value| {
        let index = if emit_events {
            let mut events = tool_events.borrow_mut();
            events.push((name.to_owned(), input.clone(), false));
            Some(events.len() - 1)
        } else {
            None
        };
        let tool_ctx = ctx_owned.clone();
        let hooks = hooks_owned.clone();
        let cancel = cancel_owned.clone();
        let mcp = mcp_owned.clone();
        let allowed = allowed_owned.clone();
        let store_inner = store_owned.clone();
        let sid_inner = sid_owned.clone();
        let opts = opts_owned.clone();
        let params = params_owned.clone();
        let stats = Rc::clone(&hook_stats);
        let event_sink = Rc::clone(&tool_events);
        let name = name.to_owned();
        let input = input.clone();
        Box::pin(async move {
            let out = if name == "codemode" {
                ToolOutput::err("codemode cannot call itself")
            } else if !super::setup::tool_allowed(allowed.as_deref(), &name) {
                ToolOutput::err(format!("tool '{name}' is not allowed for this subagent"))
            } else {
                stats.borrow_mut().record_call(&name, &input);
                if !crate::tools::shell::is_job_tool_name(&name)
                    && let Some(sid) = tool_ctx.session.as_deref()
                {
                    crate::tools::shell::record_tool_call(
                        sid,
                        crate::tools::shell::is_job_query(&name, &input),
                    );
                }
                let inner = if crate::tools::shell::is_job_tool_name(&name) {
                    super::job_control::run_job_tool_payload(store_inner, &sid_inner, &name, &input)
                        .await
                } else if mcp::is_mcp_tool_name(&name) {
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
                // media_read answers via a fresh model request (OIR-108).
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
            };
            if out.is_error
                && let Some(index) = index
            {
                event_sink.borrow_mut()[index].2 = true;
            }
            out
        })
    });
    let host = AgentHost::new(store, sid, id, params, tool_ctx, setup, cancel, opts);
    let host_hook = host.hook();
    let peer_hook = super::peer_host::peer_hook(store, sid, &tool_ctx.cwd, setup);
    let agent_stats = Rc::clone(&inner_stats);
    let agent_events = Rc::clone(&inner_events);
    let agent_hook: codemode::AgentHook = Rc::new(move |name: &str, input: &Value| {
        let index = if emit_events {
            let mut events = agent_events.borrow_mut();
            events.push((name.to_owned(), input.clone(), false));
            Some(events.len() - 1)
        } else {
            None
        };
        agent_stats.borrow_mut().record_call(name, input);
        let future = super::peer_host::route(name, input, &peer_hook, &host_hook);
        let done_stats = Rc::clone(&agent_stats);
        let done_events = Rc::clone(&agent_events);
        Box::pin(async move {
            let out = future.await;
            if out.is_error {
                done_stats.borrow_mut().record_error();
                if let Some(index) = index {
                    done_events.borrow_mut()[index].2 = true;
                }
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
    if emit_events {
        for (name, input, is_error) in inner_events.borrow_mut().drain(..) {
            on_event(TurnEvent::InnerToolCall {
                name,
                input,
                is_error,
            });
        }
    }
    // Spill oversized logs like any other tool over MAX_OUTPUT.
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
