//! Per-turn resource preparation and one-turn execution for the daemon.
use super::proto::{CostLine, Line, UsageLine};
use super::session_lease::session_run_factory;
use super::session_run::runtime_error;
use super::shared::Shared;
use super::turn_helpers::{model_resolver, report_path};
use crate::client::cli::{turn_limits, turn_max_tokens};
use crate::kernel::catalog::{Cost, ModelSpec};
use crate::kernel::config::Config;
use crate::kernel::cost;
use crate::kernel::llm::{StreamOptions, Usage};
use crate::kernel::stats::SessionStats;
use crate::kernel::store::{HeadMark, Store};
use crate::kernel::turn::{self, SteerQueue, TurnError, TurnEvent, TurnParams};
use crate::tools::ToolCtx;
use std::{path::Path, sync::Arc};
use tokio_util::sync::CancellationToken;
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
    spec: Option<&ModelSpec>,
) -> Line {
    let spec_cost = spec.map_or_else(Cost::default, |s| s.caps.cost);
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
        cost: CostLine::from(&cost::compute(usage, &spec_cost)),
    }
}
fn stream_options(cfg: &Config, spec: &ModelSpec, sid: &str, effort: &str) -> StreamOptions {
    StreamOptions {
        spec: Some(spec.clone()),
        effort: effort.to_owned(),
        fast: cfg.fast,
        cache_retention: cfg.cache_retention,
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
    let Some(model) = cfg.model.clone() else {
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
    let opts = stream_options(cfg, &spec, sid, &cfg.effort);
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
        system_prebuilt: bundle.root_system.clone(),
        steer: SteerQueue::new(move || sessions.take_steer(&steer_sid)),
        model_resolver: Some(model_resolver(cfg)),
        session_run: Some(session_run_factory(shared.sessions.clone())),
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
/// Runner-loop turn end (B6/N2): PendingWake breaks only on `StoreError`
/// (wake re-queued; retrying tight-loops) and cancellation, not `LlmError`.
pub(super) enum OneTurn {
    Done,
    Cancelled,
    StoreError,
    LlmError,
}
impl TurnCtx<'_> {
    /// Emit the Result line for a finished turn attempt: computes the
    /// report path and stats delta shared by every outcome branch.
    #[allow(clippy::too_many_arguments)]
    fn emit_result(
        &self,
        emit: &mut dyn FnMut(Line),
        before: &SessionStats,
        mark: Option<HeadMark>,
        accumulated: &str,
        stop_reason: Option<&str>,
        is_error: bool,
        error: Option<&str>,
        steps: usize,
        usage: &Usage,
    ) {
        let report = report_path(self.is_text, accumulated);
        let stats = match mark {
            Some(m) => SessionStats::delta_since(&self.store, self.sid, m, before),
            None => SessionStats::of_session(&self.store, self.sid).since(before),
        };
        emit(result_line(
            self.sid,
            &self.model,
            &self.model_name,
            stop_reason,
            is_error,
            error,
            accumulated,
            &report,
            steps,
            &stats,
            usage,
            self.opts.spec.as_ref(),
        ));
    }
}

pub(super) async fn run_one_turn(
    ctx: &mut TurnCtx<'_>,
    prompt: Option<&str>,
    cancel: &CancellationToken,
    emit: &mut dyn FnMut(Line),
) -> OneTurn {
    let mut accumulated = String::new();
    let before = SessionStats::of_session(&ctx.store, ctx.sid);
    let mark = ctx.store.head_mark(ctx.sid).ok();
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
        turn::run_turn(
            &mut ctx.store,
            turn::TurnRun {
                sid: ctx.sid,
                prompt,
                params: &ctx.params,
                tool_ctx: &ctx.tool_ctx,
                opts: &ctx.opts,
                cancel,
                limits: turn_limits(ctx.cfg),
                subagents: ctx.cfg.subagents,
                mcp: ctx.mcp.clone(),
                templates: ctx.cfg.subagent_templates.clone(),
                peer_templates: ctx.cfg.peer_templates.clone(),
                peer_errors: ctx.cfg.peer_errors.clone(),
                peer_max_parallel: ctx.cfg.peer_max_parallel,
            },
            &mut on_text,
            &mut on_event,
        )
        .await
    };
    if let Err(TurnError::Cancelled) = outcome {
        let _ = ctx.store.flush();
        ctx.emit_result(
            emit,
            &before,
            mark,
            &accumulated,
            Some("cancelled"),
            false,
            None,
            0,
            &Usage::default(),
        );
        return OneTurn::Cancelled;
    }
    let store_err = matches!(&outcome, Err(TurnError::Store(_)));
    let outcome = outcome
        .map_err(|e| e.to_string())
        .and_then(|outcome| match ctx.store.flush() {
            Ok(()) => Ok(outcome),
            Err(e) => Err(format!("failed to flush session events: {e}")),
        });
    match outcome {
        Err(message) => {
            if !ctx.is_text {
                ctx.emit_result(
                    emit,
                    &before,
                    mark,
                    &accumulated,
                    None,
                    true,
                    Some(&message),
                    0,
                    &Usage::default(),
                );
            }
            runtime_error(emit, message);
            if store_err {
                OneTurn::StoreError
            } else {
                OneTurn::LlmError
            }
        }
        Ok(outcome) => {
            ctx.emit_result(
                emit,
                &before,
                mark,
                &accumulated,
                outcome.stop_reason.as_deref(),
                false,
                None,
                outcome.steps,
                &outcome.usage,
            );
            OneTurn::Done
        }
    }
}
