//! Host-mode MCP tool dispatch (OIR-157/158): the daemon side of `oir
//! mcp-serve`. The shim forwards MCP `tools/list` and `tools/call` here
//! over the daemon socket; peer calls land in the same peer job registry
//! the in-process turn tools use, agent calls go to the host session's
//! turn-independent subagent service.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::kernel::config::{CliOverrides, Config};
use crate::kernel::peer::{self, PeerCtx};
use crate::kernel::subagent;
use crate::kernel::turn::HostAgentService;

use super::host_tokens::HostBinding;
use super::peer_host::DaemonOirHost;
use super::proto::{ErrorKind, Line};
use super::shared::Shared;

fn runtime_error(message: String) -> Line {
    Line::Error {
        kind: ErrorKind::Runtime,
        message,
    }
}

fn config_error(message: String) -> Line {
    Line::Error {
        kind: ErrorKind::Config,
        message,
    }
}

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

/// Resolve a shim token to the binding it may act for; the token must
/// belong to the session id the shim names.
fn bind(shared: &Shared, token: &str, session_id: &str) -> Result<HostBinding, String> {
    match shared.host.get(token) {
        Some(binding) if binding.session_id == session_id => Ok(binding),
        Some(_) => Err("host token does not match the session".to_owned()),
        None => Err("unknown host token".to_owned()),
    }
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
/// service and return the ack line.
pub(crate) async fn handle_tool(
    shared: &Arc<Shared>,
    token: &str,
    session_id: &str,
    tool: &str,
    input: &Value,
) -> Line {
    let binding = match bind(shared, token, session_id) {
        Ok(binding) => binding,
        Err(message) => return runtime_error(message),
    };
    if subagent::is_agent_tool(tool) {
        let service = match agent_service(shared, &binding).await {
            Ok(service) => service,
            Err(message) => return config_error(message),
        };
        return match service.call(tool, input).await {
            Ok(body) => Line::HostToolAck {
                session_id: binding.session_id,
                tool: tool.to_owned(),
                body,
            },
            Err(message) => runtime_error(message),
        };
    }
    if !peer::is_peer_tool(tool) {
        return runtime_error(format!("unknown host tool {tool:?}"));
    }
    let cfg = match config_for(shared, &binding) {
        Ok(cfg) => cfg,
        Err(message) => return config_error(message),
    };
    let store = match store_for(shared, &cfg) {
        Ok(store) => store,
        Err(message) => return runtime_error(message),
    };
    let ctx = PeerCtx {
        store,
        parent_sid: binding.session_id.clone(),
        cwd: binding.cwd.clone(),
        templates: cfg.peer_templates.clone(),
        errors: cfg.peer_errors.clone(),
        max_parallel: cfg.peer_max_parallel,
        oir_host: Some(Arc::new(DaemonOirHost::new(Arc::clone(shared)))),
    };
    match peer::call_tool(&ctx, tool, input).await {
        Ok(body) => Line::HostToolAck {
            session_id: binding.session_id,
            tool: tool.to_owned(),
            body,
        },
        Err(message) => runtime_error(message),
    }
}

/// One MCP `tools/list`: the six host-mode tool definitions.
pub(crate) fn handle_tools(shared: &Arc<Shared>, token: &str) -> Line {
    let Some(binding) = shared.host.get(token) else {
        return runtime_error("unknown host token".to_owned());
    };
    let cfg = match config_for(shared, &binding) {
        Ok(cfg) => cfg,
        Err(message) => return config_error(message),
    };
    Line::HostTools {
        tools: tool_defs(&cfg),
    }
}

/// The six host-mode MCP tool definitions (name / description / inputSchema).
fn tool_defs(cfg: &Config) -> Vec<Value> {
    let presets = cfg.subagent_templates.as_slice();
    let peers = cfg.peer_templates.as_slice();
    vec![
        json!({
            "name": subagent::PROMPT_NAME,
            "description": subagent::prompt_description(cfg.subagents, presets),
            "inputSchema": subagent::prompt_schema(presets),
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
            "description": peer::prompt_description(peers),
            "inputSchema": peer::prompt_schema(peers),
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
