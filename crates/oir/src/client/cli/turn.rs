use std::io::Write as _;
use std::path::Path;

use crate::kernel::agent;
use crate::kernel::config::Config;
use crate::kernel::cost;
use crate::kernel::dispatch;
use crate::kernel::llm::{StreamOptions, Usage};
use crate::kernel::mcp;
use crate::kernel::scope::Scope;
use crate::kernel::skills;
use crate::kernel::store::{SessionOptions, Store};
use crate::kernel::subagent;
use crate::kernel::turn::{self, TurnEvent, TurnParams};
use crate::tools::ToolCtx;

use super::prompt::{PromptParts, load_command_set, prepare_command_prompt, select_turn_model};
use super::run::{load_skills, prompt_section_for};

pub(super) use super::events::{ResultMeta, result_json_line, stream_event_line};

/// Map resolved config sub-agent keys into turn limits.
pub(super) fn turn_limits(cfg: &Config) -> subagent::Limits {
    subagent::Limits::from_config(cfg)
}

pub(super) async fn run_turn_cli(cfg: &Config, prompt: &PromptParts) -> Result<(), String> {
    if !cfg.no_save
        && let Some(parent) = cfg.db.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)
            .map_err(|e| format!("failed to create db directory {}: {e}", parent.display()))?;
    }
    let mut store = Store::open(&cfg.db)
        .map_err(|e| format!("failed to open db {}: {e:?}", cfg.db.display()))?;
    let sid = ensure_session(&mut store, cfg)?;
    // Kernel-open skills snapshot (prompt injection; expand uses it too).
    let skills_reg = load_skills(cfg);
    let command_set = load_command_set(cfg);
    let prepared = prepare_command_prompt(&command_set, prompt);
    let (model_opt, model_warning) = select_turn_model(cfg, prepared.model.as_deref());
    if let Some(warning) = model_warning {
        eprintln!("{warning}");
    }
    let Some(model) = model_opt else {
        let known = cfg.known_model_ids();
        return Err(if known.is_empty() {
            "no model configured: set `model` in config.json or pass -m (no models are configured)"
                .to_string()
        } else {
            format!(
                "no model configured: set `model` in config.json or pass -m with one of the configured models ({})",
                known.join(", ")
            )
        });
    };
    let spec = cfg.resolve_model(&model).map_err(|e| e.to_string())?;
    check_image_input(&model, &spec.caps, prompt.image_count)?;
    let model_name = spec.caps.name.clone().unwrap_or_else(|| model.clone());
    let opts = stream_options(cfg, &spec, &sid);
    let gate = dispatch::load_gate_ctx(&cfg.cwd, cfg.mode)?.with_write_roots(&cfg.write_roots);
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
    let result_model = model.clone();
    let scope = Scope::root();
    let (max_steps, max_tokens) = limit_params(cfg, &spec.caps);
    let params = TurnParams {
        model,
        max_steps,
        max_tokens,
        compact_threshold: cfg.compact_threshold,
        context_window: spec.caps.context_window,
        hooks: cfg.hooks.clone(),
        system_prompt: Some(agent::system_prompt_with_skills(&prompt_section_for(
            cfg,
            &skills_reg,
        ))),
        command: prepared.command.clone(),
    };
    let is_text = cfg.output_format == "text";
    let is_stream = cfg.output_format == "stream-json";
    let accumulated = std::rc::Rc::new(std::cell::RefCell::new(String::new()));
    let ev_acc = accumulated.clone();
    let ev_sid = sid.clone();
    let mut on_event = move |event: TurnEvent| {
        if let TurnEvent::TextDelta(t) = &event {
            ev_acc.borrow_mut().push_str(t);
        }
        if is_stream {
            println!("{}", stream_event_line(&ev_sid, &event));
            let _ = std::io::stdout().flush();
        }
    };
    let mut on_text = |t: &str| {
        if is_text {
            print!("{t}");
            let _ = std::io::stdout().flush();
        }
    };
    let mcp_supervisor = if cfg.mcp_servers.is_empty() {
        None
    } else {
        Some(std::sync::Arc::new(
            mcp::Supervisor::connect(&cfg.mcp_servers, &cfg.cwd).await,
        ))
    };
    // /<name> [args] expansion: custom commands already expanded by
    // prepare_command_prompt (OIR-37 before OIR-35); skills now expand the
    // de-prefixed base, then the attachment prefix is re-joined (answers Q2).
    let effective_prompt = PromptParts {
        prefix: prompt.prefix.clone(),
        base: skills::expand_slash(&skills_reg, &cfg.cwd, &prepared.base)
            .unwrap_or_else(|| prepared.base.clone()),
        image_count: prompt.image_count,
    }
    .joined();
    let outcome = turn::run_turn_with_events_mcp(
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
    .await;
    match outcome {
        Err(e) => {
            if !is_text {
                let usage = Usage::default();
                let meta = ResultMeta {
                    model: &result_model,
                    model_name: &model_name,
                    cost: cost::compute(&usage, &spec.caps.cost),
                };
                println!(
                    "{}",
                    result_json_line(
                        &sid,
                        &meta,
                        None,
                        true,
                        Some(&e.to_string()),
                        &accumulated.borrow(),
                        0,
                        &usage,
                    )
                );
            }
            Err(e.to_string())
        }
        Ok(outcome) => {
            if is_text {
                println!();
            } else {
                let meta = ResultMeta {
                    model: &result_model,
                    model_name: &model_name,
                    cost: cost::compute(&outcome.usage, &spec.caps.cost),
                };
                println!(
                    "{}",
                    result_json_line(
                        &sid,
                        &meta,
                        outcome.stop_reason.as_deref(),
                        false,
                        None,
                        &accumulated.borrow(),
                        outcome.steps,
                        &outcome.usage,
                    )
                );
            }
            Ok(())
        }
    }
}

/// Turn limits from resolved config: `max_steps` as configured (config
/// default 200) and `max_tokens` falling back to the model's `maxTokens`
/// (default 16384) when the global `max_tokens` is unset (0). An explicit
/// global `max_tokens` still wins.
pub(super) fn limit_params(cfg: &Config, caps: &crate::kernel::catalog::ModelCaps) -> (usize, u32) {
    let max_steps = usize::try_from(cfg.max_steps).unwrap_or(usize::MAX);
    let max_tokens = if cfg.max_tokens != 0 {
        cfg.max_tokens
    } else {
        caps.max_tokens
    };
    (max_steps, max_tokens)
}

/// Reject --image attachments when the resolved model does not declare
/// image input capability, before any request reaches the provider.
pub(super) fn check_image_input(
    model: &str,
    caps: &crate::kernel::catalog::ModelCaps,
    image_count: usize,
) -> Result<(), String> {
    if image_count > 0 && !caps.accepts_image() {
        return Err(format!(
            "model {model} does not accept image input (add \"image\" to models.{model}.input)"
        ));
    }
    Ok(())
}

fn stream_options(
    cfg: &Config,
    spec: &crate::kernel::catalog::ModelSpec,
    sid: &str,
) -> StreamOptions {
    StreamOptions {
        spec: Some(spec.clone()),
        effort: cfg.effort.clone(),
        fast: cfg.fast,
        prompt_cache: cfg.prompt_cache,
        cache_key: sid.to_owned(),
        ..StreamOptions::default()
    }
}

/// Resolve the target session (answers Q3, oi semantics): a pinned
/// --session id must exist (else "no session <id>"); --continue picks
/// the newest session for this cwd, or creates one when none exist;
/// otherwise a fresh session is created.
pub(super) fn ensure_session(store: &mut Store, cfg: &Config) -> Result<String, String> {
    let cwd_s = cfg.cwd.to_string_lossy().into_owned();
    if let Some(id) = &cfg.session {
        return match store.get_session(id).map_err(|e| format!("{e:?}"))? {
            Some(info) => Ok(info.id),
            None => Err(format!("no session {id}")),
        };
    }
    if cfg.continue_last
        && let Some(info) = store
            .list_sessions(1000)
            .map_err(|e| format!("{e:?}"))?
            .into_iter()
            .filter(|s| s.cwd == cwd_s)
            .max_by(|a, b| {
                a.created_ns
                    .cmp(&b.created_ns)
                    .then_with(|| a.id.cmp(&b.id))
            })
    {
        return Ok(info.id);
    }
    store
        .create_session(&cwd_s, SessionOptions::default())
        .map_err(|e| format!("{e:?}"))
}
