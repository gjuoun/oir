//! Per-turn resource preparation and one-turn execution for the daemon.

use std::path::Path;
use std::sync::Arc;

use tokio_util::sync::CancellationToken;

use crate::client::cli::{select_turn_model, turn_limits, turn_max_tokens};
use crate::kernel::catalog::ModelSpec;
use crate::kernel::config::Config;
use crate::kernel::cost;
use crate::kernel::llm::{StreamOptions, Usage};
use crate::kernel::stats::SessionStats;
use crate::kernel::store::Store;
use crate::kernel::turn::{self, SteerQueue, TurnError, TurnEvent, TurnParams};
use crate::tools::ToolCtx;

use super::proto::{CostLine, Line, UsageLine};
use super::session_run::runtime_error;
use super::shared::Shared;

#[allow(clippy::too_many_arguments)]
fn result_line(
    sid: &str,
    model: &str,
    model_name: &str,
    stop_reason: Option<&str>,
    is_error: bool,
    error: Option<&str>,
    result: &str,
    report_path: &str,
    steps: usize,
    stats: &SessionStats,
    usage: &Usage,
    spec_cost: &crate::kernel::catalog::Cost,
) -> Line {
    Line::Result {
        session_id: sid.to_owned(),
        model: model.to_owned(),
        model_name: model_name.to_owned(),
        stop_reason: stop_reason.map(str::to_owned),
        is_error,
        error: error.map(str::to_owned),
        result: result.to_owned(),
        report_path: report_path.to_owned(),
        steps,
        stats: stats.clone(),
        usage: UsageLine::from(usage),
        cost: CostLine::from(&cost::compute(usage, spec_cost)),
    }
}

fn stream_options(cfg: &Config, spec: &ModelSpec, sid: &str) -> StreamOptions {
    StreamOptions {
        spec: Some(spec.clone()),
        effort: cfg.effort.clone(),
        fast: cfg.fast,
        prompt_cache: cfg.prompt_cache,
        cache_key: sid.to_owned(),
        ..StreamOptions::default()
    }
}
pub(super) struct TurnCtx<'a> {
    cfg: &'a Config,
    store: Store,
    sid: &'a str,
    model: String,
    model_name: String,
    // No second ModelSpec copy: the stream opts already carry the one
    // resolved spec (W-12); result lines read its cost from there.
    opts: StreamOptions,
    params: TurnParams,
    tool_ctx: ToolCtx,
    mcp: Option<Arc<crate::kernel::mcp::Supervisor>>,
    is_text: bool,
    is_stream: bool,
}

pub(super) async fn prepare_turn<'a>(
    cfg: &'a Config,
    shared: &Arc<Shared>,
    sid: &'a str,
    store: Store,
    emit: &mut dyn FnMut(Line),
) -> Option<TurnCtx<'a>> {
    let mcp = shared.supervisor(cfg).await;
    let bundle = shared.bundle(cfg, shared.process_env());
    let (model_opt, model_warning) = select_turn_model(cfg);
    if let Some(warning) = model_warning {
        emit(Line::Warning { message: warning });
    }
    let Some(model) = model_opt else {
        let known = cfg.known_model_ids();
        let msg = if known.is_empty() {
            "no model configured: set `model` in config.json or pass -m (no models are configured)"
                .to_string()
        } else {
            format!(
                "no model configured: set `model` in config.json or pass -m with one of the configured models ({})",
                known.join(", ")
            )
        };
        runtime_error(emit, msg);
        return None;
    };
    let spec = match cfg.resolve_model(&model) {
        Ok(spec) => spec,
        Err(e) => {
            runtime_error(emit, e.to_string());
            return None;
        }
    };
    let model_name = spec.caps.name.clone().unwrap_or_else(|| model.clone());
    let context_window = spec.caps.context_window;
    let max_tokens = turn_max_tokens(cfg, &spec.caps);
    let media_read = match cfg.resolve_media_read() {
        Ok(map) => map,
        Err(message) => {
            runtime_error(emit, message);
            return None;
        }
    };
    let opts = stream_options(cfg, &spec, sid);
    let tool_ctx = ToolCtx {
        cwd: cfg.cwd.clone(),
        data_dir: cfg.db.parent().map(Path::to_path_buf),
        session: Some(sid.to_owned()),
        bash_timeout_ms: None,
    };
    let sessions = shared.sessions.clone();
    let steer_sid = sid.to_owned(); // steering reads the session's queue
    let params = TurnParams {
        model: model.clone(),
        media_read,
        max_tokens,
        context_window,
        hooks: bundle.hooks.clone(),
        system_prompt: Some(bundle.system_prompt.clone()),
        append_system_prompt: bundle.append_system_prompt.clone(),
        layerfs_section: turn::layerfs_config_section(cfg, shared.process_env(), sid),
        system_prebuilt: bundle.root_system.clone(),
        steer: SteerQueue::new(move || sessions.take_steer(&steer_sid)),
        oir_host: Some(Arc::new(super::peer_host::DaemonOirHost::new(Arc::clone(
            shared,
        )))),
    };
    Some(TurnCtx {
        cfg,
        store,
        sid,
        model,
        model_name,
        opts,
        params,
        tool_ctx,
        mcp,
        is_text: cfg.output_format == "text",
        is_stream: cfg.output_format == "stream-json",
    })
}

/// Report files are only consumed by JSON/stream-json results; text mode
/// skips the write so each text turn saves the mkdir + file write.
fn report_path(is_text: bool, text: &str) -> String {
    if is_text {
        String::new()
    } else {
        crate::kernel::subagent::write_report(text).unwrap_or_default()
    }
}

/// Runs one turn; returns true when it was cancelled by stop.
pub(super) async fn run_one_turn(
    ctx: &mut TurnCtx<'_>,
    prompt: &str,
    cancel: &CancellationToken,
    emit: &mut dyn FnMut(Line),
) -> bool {
    let mut accumulated = String::new();
    let before = SessionStats::of_session(&ctx.store, ctx.sid);
    let outcome = {
        let mut on_text = |_t: &str| {};
        let mut on_event = |event: TurnEvent| {
            if let TurnEvent::TextDelta(text) = &event {
                accumulated.push_str(text);
            }
            let forward = match &event {
                TurnEvent::TextDelta(_) => ctx.is_text || ctx.is_stream,
                TurnEvent::ToolCall { .. } => ctx.is_stream || ctx.cfg.interactive,
                TurnEvent::InnerToolCall { .. } => ctx.cfg.interactive,
                _ => ctx.is_stream,
            };
            if forward {
                emit(Line::from_event(ctx.sid, &event));
            }
        };
        turn::run_turn_with_events_mcp(
            &mut ctx.store,
            ctx.sid,
            prompt,
            &ctx.params,
            &ctx.tool_ctx,
            &ctx.opts,
            cancel,
            turn_limits(ctx.cfg),
            ctx.cfg.subagents,
            ctx.mcp.clone(),
            ctx.cfg.subagent_templates.clone(),
            ctx.cfg.peer_templates.clone(),
            ctx.cfg.peer_errors.clone(),
            ctx.cfg.peer_max_parallel,
            &mut on_text,
            &mut on_event,
        )
        .await
    };
    let spec_cost = ctx
        .opts
        .spec
        .as_ref()
        .map_or_else(crate::kernel::catalog::Cost::default, |s| s.caps.cost);
    if let Err(TurnError::Cancelled) = outcome {
        let _ = ctx.store.flush();
        let report = report_path(ctx.is_text, &accumulated);
        let stats = SessionStats::of_session(&ctx.store, ctx.sid).since(&before);
        emit(result_line(
            ctx.sid,
            &ctx.model,
            &ctx.model_name,
            Some("cancelled"),
            false,
            None,
            &accumulated,
            &report,
            0,
            &stats,
            &Usage::default(),
            &spec_cost,
        ));
        return true;
    }
    let outcome = outcome
        .map_err(|e| e.to_string())
        .and_then(|outcome| match ctx.store.flush() {
            Ok(()) => Ok(outcome),
            Err(e) => Err(format!("failed to flush session events: {e}")),
        });
    match outcome {
        Err(message) => {
            if !ctx.is_text {
                let report = report_path(ctx.is_text, &accumulated);
                let stats = SessionStats::of_session(&ctx.store, ctx.sid).since(&before);
                emit(result_line(
                    ctx.sid,
                    &ctx.model,
                    &ctx.model_name,
                    None,
                    true,
                    Some(&message),
                    &accumulated,
                    &report,
                    0,
                    &stats,
                    &Usage::default(),
                    &spec_cost,
                ));
            }
            runtime_error(emit, message);
        }
        Ok(outcome) => {
            let report = report_path(ctx.is_text, &accumulated);
            let stats = SessionStats::of_session(&ctx.store, ctx.sid).since(&before);
            emit(result_line(
                ctx.sid,
                &ctx.model,
                &ctx.model_name,
                outcome.stop_reason.as_deref(),
                false,
                None,
                &accumulated,
                &report,
                outcome.steps,
                &stats,
                &outcome.usage,
                &spec_cost,
            ));
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::report_path;

    #[test]
    fn text_mode_skips_report_path() {
        assert_eq!(report_path(true, "hello"), "");
    }
}
