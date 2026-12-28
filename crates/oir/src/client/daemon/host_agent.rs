//! Builds a host session's turn-independent subagent service (OIR-158)
//! from the daemon config: the same root-level pieces a daemon turn would
//! hand the turn loop, minus the loop itself.

use std::sync::Arc;

use crate::client::cli::{select_turn_model, turn_limits, turn_max_tokens};
use crate::kernel::config::Config;
use crate::kernel::llm::StreamOptions;
use crate::kernel::store::Store;
use crate::kernel::turn::{self, HostAgentService, SteerQueue, TurnParams};
use crate::tools::ToolCtx;

use super::peer_host::DaemonOirHost;
use super::shared::Shared;

/// Builds the host session's agent service from cfg.
pub(crate) async fn build(
    cfg: &Config,
    shared: &Arc<Shared>,
    store: Store,
    sid: &str,
) -> Result<HostAgentService, String> {
    let bundle = shared.bundle(cfg, shared.process_env());
    let (model_opt, _warning) = select_turn_model(cfg);
    let model = model_opt.ok_or_else(|| "no model configured".to_owned())?;
    let spec = cfg.resolve_model(&model).map_err(|e| e.to_string())?;
    let max_tokens = turn_max_tokens(cfg, &spec.caps);
    let media_read = cfg.resolve_media_read()?;
    let opts = StreamOptions {
        spec: Some(spec.clone()),
        effort: cfg.effort.clone(),
        fast: cfg.fast,
        prompt_cache: cfg.prompt_cache,
        cache_key: sid.to_owned(),
        ..StreamOptions::default()
    };
    let tool_ctx = ToolCtx {
        cwd: cfg.cwd.clone(),
        data_dir: cfg.db.parent().map(std::path::Path::to_path_buf),
        session: Some(sid.to_owned()),
        bash_timeout_ms: None,
    };
    let params = TurnParams {
        model,
        media_read,
        max_tokens,
        context_window: spec.caps.context_window,
        hooks: bundle.hooks.clone(),
        system_prompt: Some(bundle.system_prompt.clone()),
        append_system_prompt: bundle.append_system_prompt.clone(),
        layerfs_section: turn::layerfs_config_section(cfg, shared.process_env(), sid),
        system_prebuilt: bundle.root_system.clone(),
        steer: SteerQueue::default(),
        oir_host: Some(Arc::new(DaemonOirHost::new(Arc::clone(shared)))),
    };
    let mcp = shared.supervisor(cfg).await;
    Ok(HostAgentService::new(
        store,
        sid.to_owned(),
        params,
        tool_ctx,
        opts,
        turn_limits(cfg),
        cfg.subagents,
        mcp,
        cfg.subagent_templates.clone(),
        cfg.peer_templates.clone(),
        cfg.peer_errors.clone(),
        cfg.peer_max_parallel,
    ))
}

#[cfg(test)]
#[path = "tests/host_agent.rs"]
mod tests;
