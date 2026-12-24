use super::compact::{compact, overflow_error, request_bytes};
use super::*;
use crate::kernel::llm::StreamResult;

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
) -> Result<StreamResult, TurnError> {
    let emit_events = setup.emit_events;
    let result = loop {
        let mut events = store.head_path(sid)?;
        let mut vis = context::visible(&events);
        let mut estimate = context::estimate_visible(&events);
        if context::over_threshold(estimate, params.compact_threshold)
            && context::minimal_cut(&events, vis.start) > vis.start
        {
            let limit = context::limit(params.compact_threshold, 0, context::SUMMARY_MAX_TOKENS);
            let budget = context::keep_budget(limit, estimate);
            if let Some(usage) = compact(
                store,
                sid,
                &params.model,
                context::CompactMode::Cached,
                estimate,
                budget,
                0,
                opts,
                cancel,
            )
            .await?
            {
                total.input_tokens += usage.input_tokens;
                total.output_tokens += usage.output_tokens;
                events = store.head_path(sid)?;
                vis = context::visible(&events);
                estimate = context::estimate_visible(&events);
            }
        }
        let messages = match vis.compaction {
            Some(ci) => context::replay_messages(&events, &events[ci].payload),
            None => agent::build_messages(&events),
        };
        let req = Request {
            model: params.model.clone(),
            system: Some(setup.system.clone()),
            messages,
            tools: tool_defs_for(setup),
            max_tokens: params.max_tokens,
        };
        let req_bytes = request_bytes(&req);
        match stream_with(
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
                break result;
            }
            Err(err) if err.overflow() && *overflows < 2 => {
                *overflows += 1;
                let cap = context::tokens_of_bytes(req_bytes) / 2;
                if let Some(usage) = compact(
                    store,
                    sid,
                    &params.model,
                    context::CompactMode::Condensed,
                    estimate,
                    0,
                    cap,
                    opts,
                    cancel,
                )
                .await?
                {
                    total.input_tokens += usage.input_tokens;
                    total.output_tokens += usage.output_tokens;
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
