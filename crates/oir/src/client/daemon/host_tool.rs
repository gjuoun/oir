//! Host-mode MCP tool dispatch (OIR-157/158): the daemon side of the
//! loopback HTTP MCP endpoint. Peer calls land in the same peer job
//! registry the in-process turn tools use, agent calls go to the host
//! session's turn-independent subagent service.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::kernel::config::{CliOverrides, Config};
use crate::kernel::peer::{self, PeerCtx};
use crate::kernel::subagent;
use crate::kernel::turn::HostAgentService;

use super::host_tokens::HostBinding;
use super::peer_host::DaemonOirHost;
use super::shared::Shared;

fn config_for(shared: &Arc<Shared>, binding: &HostBinding) -> Result<Arc<Config>, String> {
    let env = shared.process_env();
    shared
        .config(&binding.cwd, &CliOverrides::default(), env)
        .map_err(|e| e.to_string())
}

fn store_for(shared: &Arc<Shared>, cfg: &Config) -> Result<crate::kernel::store::Store, String> {
    shared
        .store(cfg)
        .map_err(|e| format!("failed to open db {}: {e:?}", cfg.db.display()))
}

/// The cached subagent service of a host session, built on first use.
async fn agent_service(
    shared: &Arc<Shared>,
    binding: &HostBinding,
) -> Result<Arc<HostAgentService>, String> {
    if let Some(service) = shared.host.agent(&binding.session_id) {
        return Ok(service);
    }
    let cfg = config_for(shared, binding)?;
    let store = store_for(shared, &cfg)?;
    let service =
        Arc::new(super::host_agent::build(&cfg, shared, store, &binding.session_id).await?);
    shared
        .host
        .set_agent(binding.session_id.clone(), Arc::clone(&service));
    Ok(service)
}

/// One MCP `tools/call`: dispatch into the peer tools or the agent
/// service, returning the ack body JSON text or an error message.
pub(crate) async fn handle_tool(
    shared: &Arc<Shared>,
    token: &str,
    tool: &str,
    input: &Value,
) -> Result<String, String> {
    let Some(binding) = shared.host.get(token) else {
        return Err("unknown host token".to_owned());
    };
    if subagent::is_agent_tool(tool) {
        let service = agent_service(shared, &binding).await?;
        return service.call(tool, input).await;
    }
    if !peer::is_peer_tool(tool) {
        return Err(format!("unknown host tool {tool:?}"));
    }
    let cfg = config_for(shared, &binding)?;
    let store = store_for(shared, &cfg)?;
    let ctx = PeerCtx {
        store,
        parent_sid: binding.session_id.clone(),
        cwd: binding.cwd.clone(),
        templates: cfg.peer_templates.clone(),
        errors: cfg.peer_errors.clone(),
        max_parallel: cfg.peer_max_parallel,
        oir_host: Some(Arc::new(DaemonOirHost::new(Arc::clone(shared)))),
    };
    peer::call_tool(&ctx, tool, input).await
}

/// One MCP `tools/list`: the six static host-mode tool definitions, or an
/// error when the token is unknown.
pub(crate) fn handle_tools(shared: &Arc<Shared>, token: &str) -> Result<Vec<Value>, String> {
    if shared.host.get(token).is_none() {
        return Err("unknown host token".to_owned());
    }
    Ok(tool_defs())
}

/// The six host-mode MCP tool definitions (name / description / inputSchema).
/// They are static — no per-session preset or peer list — so every host
/// session reports the same schema and a harness's shared MCP cache (keyed
/// by server name) stays consistent across concurrent sessions; the
/// per-session lists live in the `<oir-mcp>` prompt.
fn tool_defs() -> Vec<Value> {
    vec![
        json!({
            "name": subagent::PROMPT_NAME,
            "description": subagent::host_prompt_description(),
            "inputSchema": subagent::host_prompt_schema(),
        }),
        json!({
            "name": subagent::STEER_NAME,
            "description": subagent::steer_description(),
            "inputSchema": subagent::steer_schema(),
        }),
        json!({
            "name": subagent::KILL_NAME,
            "description": subagent::kill_description(),
            "inputSchema": subagent::kill_schema(),
        }),
        json!({
            "name": peer::PROMPT_NAME,
            "description": peer::host_prompt_description(),
            "inputSchema": peer::host_prompt_schema(),
        }),
        json!({
            "name": peer::STEER_NAME,
            "description": peer::steer_description(),
            "inputSchema": peer::steer_schema(),
        }),
        json!({
            "name": peer::KILL_NAME,
            "description": peer::kill_description(),
            "inputSchema": peer::kill_schema(),
        }),
    ]
}

#[cfg(test)]
#[path = "tests/host_tool.rs"]
mod tests;
