use super::compact::{append_retries, compact, overflow_error, request_bytes};
use super::*;
use crate::kernel::llm::StreamResult;
use crate::kernel::retain::RetainCtx;

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_step(
    store: &mut Store,
    sid: &str,
    params: &TurnParams,
    setup: &TurnSetup,
    opts: &StreamOptions,
    cancel: &CancellationToken,
    on_text: &mut dyn FnMut(&str),
    on_event: &mut dyn FnMut(TurnEvent),
    total: &mut Usage,
    overflows: &mut u32,
    msg_cache: &mut agent::MessageCache,
    retain: &RetainCtx,
) -> Result<StreamResult, TurnError> {
    let emit_events = setup.emit_events;
    let result = loop {
        let mut events = store.head_path(sid)?;
        let mut vis = context::visible(&events);
        let mut estimate = context::estimate_visible_with(&events, Some(retain));
        let threshold = context::threshold(params.context_window, params.max_tokens);
        if context::over_threshold(estimate, threshold)
            && context::minimal_cut(&events, vis.start) > vis.start
        {
            let budget = context::keep_budget(threshold, estimate);
            // Boxed: compact's frame would otherwise inflate run_step's
            // frame for the whole step (per-session RSS).
            if let Some(usage) = Box::pin(compact(
                store,
                sid,
                &params.model,
                context::CompactMode::Cached,
                estimate,
                budget,
                0,
                &setup.system,
                tool_defs_arc(setup),
                Some(retain),
                opts,
                cancel,
            ))
            .await?
            {
                *total += usage;
                events = store.head_path(sid)?;
                vis = context::visible(&events);
                estimate = context::estimate_visible_with(&events, Some(retain));
            }
        }
        let messages = match vis.compaction {
            Some(ci) => context::replay_messages_with(&events, &events[ci].payload, Some(retain)),
            None => msg_cache.build_with(&events, Some(retain)),
        };
        drop(events);
        let req = Request {
            model: params.model.clone(),
            system: Some(setup.system.clone()),
            messages,
            tools: tool_defs_arc(setup),
            max_tokens: params.max_tokens,
        };
        // Owned: the messages tree is stripped for the model wait
        // (per-session RSS); rebuilt only on the overflow path below.
        match stream_with_owned(
            req,
            |delta| {
                if let StreamDelta::Text(t) = delta {
                    on_text(&t);
                    if emit_events {
                        on_event(TurnEvent::TextDelta(t));
                    }
                }
            },
            cancel,
            opts,
        )
        .await
        {
            Ok(result) => {
                *overflows = 0;
                append_retries(store, sid, result.retries)?;
                break result;
            }
            Err(err) if err.overflow() && *overflows < 2 => {
                *overflows += 1;
                // Rebuild the sizing input from the same head path
                // (message-cache hit) so request_bytes runs exactly
                // once, here only — never on the success path.
                let events = store.head_path(sid)?;
                let vis_now = context::visible(&events);
                let messages = match vis_now.compaction {
                    Some(ci) => {
                        context::replay_messages_with(&events, &events[ci].payload, Some(retain))
                    }
                    None => msg_cache.build_with(&events, Some(retain)),
                };
                let sizing = Request {
                    model: params.model.clone(),
                    system: Some(setup.system.clone()),
                    messages,
                    tools: tool_defs_arc(setup),
                    max_tokens: params.max_tokens,
                };
                let cap = context::tokens_of_bytes(request_bytes(&sizing)) / 2;
                if let Some(usage) = Box::pin(compact(
                    store,
                    sid,
                    &params.model,
                    context::CompactMode::Condensed,
                    estimate,
                    0,
                    cap,
                    &setup.system,
                    tool_defs_arc(setup),
                    Some(retain),
                    opts,
                    cancel,
                ))
                .await?
                {
                    *total += usage;
                    continue;
                }
                return Err(overflow_error(&err));
            }
            Err(err) if err.overflow() => return Err(overflow_error(&err)),
            Err(err) => return Err(err.into()),
        }
    };
    Ok(result)
}
