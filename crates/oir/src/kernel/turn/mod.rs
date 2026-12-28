//! Turn state machine.
//!
//! `run_turn` appends the user event, then loops over steps: rebuild the
//! visible context from the store head path (compacting first when the
//! threshold is crossed), stream the model, append the assistant event,
//! dispatch tool_use calls sequentially, append one tool_result per call,
//! and repeat until the model answers without tool calls. There is no step
//! limit. The submodules split the loop (`loop.rs`), per-step work
//! (`step`/`compact`/`tool_calls`/`output_cut`), prompt setup
//! (`setup`/`prompt_sections`/`pre_hooks`/`stop_hooks`), background draining
//! (`background`/`subagent`/`agent_host`/`agent_slots`) and the peer host
//! (`peer_host`).

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::kernel::agent;
use crate::kernel::codemode;
use crate::kernel::config::Subagents;
use crate::kernel::context;
use crate::kernel::dispatch;
use crate::kernel::hooks::{self, HookEvent};
use crate::kernel::llm::{
    LlmError, Request, StreamDelta, StreamOptions, ToolDef, Usage, stream_with, stream_with_owned,
};
use crate::kernel::mcp::{self, Supervisor};
use crate::kernel::store::{AppendOptions, Store};
use crate::kernel::subagent::{self, Limits};
use crate::kernel::types::kind;
use crate::tools::{ToolCtx, ToolOutput};

mod agent_control;
mod agent_host;
mod agent_slots;
mod background;
mod codemode_prompt;
mod compact;
mod compact_bytes;
mod entry;
mod hooks_notice;
mod host_agent;
mod layerfs;
mod mcp_prompt;
mod media_read;
mod output_cut;
mod params;
mod peer_host;
mod pre_hooks;
mod project_context;
mod prompt_sections;
mod setup;
mod setup_peers;
mod steer;
mod step;
mod stop_hooks;
mod tool_calls;
#[path = "loop.rs"]
mod turn_loop;
#[path = "subagent.rs"]
mod turn_subagent;

pub(crate) use entry::run_child_boxed;
pub use entry::{run_turn, run_turn_with_events, run_turn_with_events_mcp, run_turn_with_limits};
pub use host_agent::HostAgentService;
pub(crate) use layerfs::config_section as layerfs_config_section;
pub(crate) use mcp_prompt::{HarnessKind, SERVER_NAME as MCP_SERVER_NAME, host_system_prompt};
pub use params::TurnParams;
pub use params::{TurnError, TurnEvent, TurnOutcome};
pub(crate) use prompt_sections::context_fingerprint;
#[cfg(test)]
pub(crate) use setup::tool_defs_for;
pub use setup::user_event_payload;
pub(crate) use setup::{TurnSetup, tool_defs_arc};
pub(crate) use setup_peers::root_system_prompt;
pub use steer::{ChildRegistry, RunningChild, SteerQueue, VecSteer, new_child_registry};

use turn_loop::loop_impl;

#[cfg(test)]
mod tests;
