//! Session executor shared by the daemon: runs one turn and emits
//! canonical protocol lines (events, warnings, result, errors).

use std::path::Path;

use crate::client::cli::{
    PromptParts, ensure_session, limit_params, prepare_command_prompt, select_turn_model,
    turn_limits,
};
use crate::kernel::catalog::ModelSpec;
use crate::kernel::config::Config;
use crate::kernel::cost;
use crate::kernel::llm::{StreamOptions, Usage};
use crate::kernel::scope::Scope;
use crate::kernel::skills;
use crate::kernel::turn::{self, TurnEvent, TurnParams};
use crate::tools::ToolCtx;

use super::proto::{CostLine, ErrorKind, Line, UsageLine};
use super::shared::Shared;

fn runtime_error(emit: &mut dyn FnMut(Line), message: String) {
    emit(Line::Error {
        kind: ErrorKind::Runtime,
        message,
    });
}

#[allow(clippy::too_many_arguments)]
fn result_line(
    sid: &str,
    model: &str,
    model_name: &str,
    stop_reason: Option<&str>,
    is_error: bool,
    error: Option<&str>,
    result: &str,
    steps: usize,
    usage: &Usage,
    spec: &ModelSpec,
) -> Line {
    Line::Result {
        session_id: sid.to_owned(),
        model: model.to_owned(),
        model_name: model_name.to_owned(),
        stop_reason: stop_reason.map(str::to_owned),
        is_error,
        error: error.map(str::to_owned),
        result: result.to_owned(),
        steps,
        usage: UsageLine::from(usage),
        cost: CostLine::from(&cost::compute(usage, &spec.caps.cost)),
    }
}

/// Runs one headless turn, emitting canonical protocol lines to emit.
pub(crate) async fn run_session(
    cfg: &Config,
    shared: &Shared,
    prompt: &PromptParts,
    emit: &mut dyn FnMut(Line),
) {
    if !cfg.no_save
        && let Some(parent) = cfg.db.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        runtime_error(
            emit,
            format!("failed to create db directory {}: {e}", parent.display()),
        );
        return;
    }
    let mut store = match shared.store(cfg) {
        Ok(store) => store,
        Err(e) => {
            runtime_error(
                emit,
                format!("failed to open db {}: {e:?}", cfg.db.display()),
            );
            return;
        }
    };
    let sid = match ensure_session(&mut store, cfg) {
        Ok(sid) => sid,
        Err(msg) => {
            runtime_error(emit, msg);
            return;
        }
    };
    let env: std::collections::BTreeMap<String, String> = std::env::vars().collect();
    let bundle = shared.bundle(cfg, &env);
    let skills_reg: &skills::Skills = &bundle.skills;
    let command_set: &crate::kernel::commands::CommandSet = &bundle.commands;
    for warning in &command_set.warnings {
        emit(Line::Warning {
            message: format!("oir: {warning}"),
        });
    }
    let prepared = prepare_command_prompt(command_set, prompt);
    let (model_opt, model_warning) = select_turn_model(cfg, prepared.model.as_deref());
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
        return;
    };
    let spec = match cfg.resolve_model(&model) {
        Ok(spec) => spec,
        Err(e) => {
            runtime_error(emit, e.to_string());
            return;
        }
    };
    let model_name = spec.caps.name.clone().unwrap_or_else(|| model.clone());
    let opts = stream_options(cfg, &spec, &sid);
    let gate = match shared.gate_base(cfg, &env) {
        Ok(gate) => gate.with_write_roots(&cfg.write_roots),
        Err(e) => {
            runtime_error(emit, e);
            return;
        }
    };
    drop(env);
    let tool_ctx = ToolCtx {
        cwd: cfg.cwd.clone(),
        data_dir: if cfg.no_save {
            None
        } else {
            cfg.db.parent().map(Path::to_path_buf)
        },
        session: Some(sid.clone()),
        bash_timeout_ms: Some(cfg.bash_timeout_ms),
    };
    let scope = Scope::root();
    let (max_steps, max_tokens) = limit_params(cfg, &spec.caps);
    let params = TurnParams {
        model: model.clone(),
        max_steps,
        max_tokens,
        context_window: spec.caps.context_window,
        hooks: bundle.hooks.clone(),
        system_prompt: Some(bundle.system_prompt.clone()),
        append_system_prompt: bundle.append_system_prompt.clone(),
        command: prepared.command.clone(),
    };
    let is_text = cfg.output_format == "text";
    let is_stream = cfg.output_format == "stream-json";
    let mcp_supervisor = shared.supervisor(cfg).await;
    let effective_prompt = PromptParts {
        prefix: prompt.prefix.clone(),
        base: skills::expand_slash(skills_reg, &cfg.cwd, &prepared.base)
            .unwrap_or_else(|| prepared.base.clone()),
    }
    .joined();
    let mut accumulated = String::new();
    let outcome = {
        let mut on_text = |_t: &str| {};
        let mut on_event = |event: TurnEvent| {
            if let TurnEvent::TextDelta(text) = &event {
                accumulated.push_str(text);
            }
            let forward = match &event {
                TurnEvent::TextDelta(_) => is_text || is_stream,
                _ => is_stream,
            };
            if forward {
                emit(Line::from_event(&sid, &event));
            }
        };
        turn::run_turn_with_events_mcp(
            &mut store,
            &sid,
            &effective_prompt,
            &params,
            &gate,
            &tool_ctx,
            &opts,
            scope.token(),
            turn_limits(cfg),
            cfg.subagents,
            mcp_supervisor,
            &mut on_text,
            &mut on_event,
        )
        .await
    };
    let outcome = outcome
        .map_err(|e| e.to_string())
        .and_then(|outcome| match store.flush() {
            Ok(()) => Ok(outcome),
            Err(e) => Err(format!("failed to flush session events: {e}")),
        });
    match outcome {
        Err(message) => {
            if !is_text {
                let usage = Usage::default();
                emit(result_line(
                    &sid,
                    &model,
                    &model_name,
                    None,
                    true,
                    Some(&message),
                    &accumulated,
                    0,
                    &usage,
                    &spec,
                ));
            }
            runtime_error(emit, message);
        }
        Ok(outcome) => {
            emit(result_line(
                &sid,
                &model,
                &model_name,
                outcome.stop_reason.as_deref(),
                false,
                None,
                &accumulated,
                outcome.steps,
                &outcome.usage,
                &spec,
            ));
        }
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
