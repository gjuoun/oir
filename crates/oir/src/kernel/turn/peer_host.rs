//! Host for codemode inner peer_prompt/peer_steer/peer_kill calls
//! and the direct (non-codemode) tool branch: builds the PeerCtx
//! from the turn setup and dispatches into kernel::peer::call_tool.

use std::path::Path;
use std::rc::Rc;

use serde_json::Value;

use super::*;
use crate::kernel::codemode::{AgentFuture, AgentHook};
use crate::kernel::peer::{PeerCtx, is_peer_tool};
use crate::tools::ToolOutput;

/// Build the PeerCtx for one turn from store/session/setup.
pub(super) fn peer_ctx(store: &Store, sid: &str, cwd: &Path, setup: &TurnSetup) -> PeerCtx {
    PeerCtx {
        store: store.clone(),
        parent_sid: sid.to_owned(),
        cwd: cwd.to_path_buf(),
        templates: setup.peer_templates.clone(),
        errors: setup.peer_errors.clone(),
        max_parallel: setup.peer_max_parallel,
    }
}

/// Run one peer tool call to a ToolOutput (ack or error string).
pub(super) async fn dispatch_peer(
    store: &Store,
    sid: &str,
    cwd: &Path,
    setup: &TurnSetup,
    name: &str,
    input: &Value,
) -> ToolOutput {
    if !is_peer_tool(name) {
        return ToolOutput::err(format!("unknown peer tool {name}"));
    }
    if setup.depth > 0 {
        return ToolOutput::err("subagents cannot spawn subagents");
    }
    if !setup.allows_tool(name) {
        return ToolOutput::err(format!("tool '{name}' is not allowed for this subagent"));
    }
    let ctx = peer_ctx(store, sid, cwd, setup);
    match crate::kernel::peer::call_tool(&ctx, name, input).await {
        Ok(ack) => ToolOutput::ok(ack),
        Err(e) => ToolOutput::err(e),
    }
}

/// Route one inner call to the peer hook or the agent hook by name.
pub(super) fn route(name: &str, input: &Value, peer: &AgentHook, agent: &AgentHook) -> AgentFuture {
    if is_peer_tool(name) {
        peer(name, input)
    } else {
        agent(name, input)
    }
}

/// AgentHook routing peer inner calls to dispatch_peer; other
/// names are rejected here (the agent host owns them).
pub(super) fn peer_hook(store: &Store, sid: &str, cwd: &Path, setup: &TurnSetup) -> AgentHook {
    let ctx = peer_ctx(store, sid, cwd, setup);
    let is_subagent = setup.depth > 0;
    let allowed = setup.allowed_tools.clone();
    Rc::new(move |name: &str, input: &Value| {
        let name = name.to_owned();
        let input = input.clone();
        let ctx = ctx.clone();
        let allowed = allowed.clone();
        Box::pin(async move {
            if !is_peer_tool(&name) {
                return ToolOutput::err(format!("unknown peer tool {name}"));
            }
            if is_subagent {
                return ToolOutput::err("subagents cannot spawn subagents");
            }
            if !crate::kernel::turn::setup::tool_allowed(allowed.as_deref(), &name) {
                return ToolOutput::err(format!("tool '{name}' is not allowed for this subagent"));
            }
            match crate::kernel::peer::call_tool(&ctx, &name, &input).await {
                Ok(ack) => ToolOutput::ok(ack),
                Err(e) => ToolOutput::err(e),
            }
        })
    })
}
