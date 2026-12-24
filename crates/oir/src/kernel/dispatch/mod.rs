//! Tool dispatch: resolve -> gate -> execute -> tool_result (owner: OIR-16 / M1-T5, wave 2).
//!
//! One call at a time, in the model's tool_use order (answers Q1:
//! parallel scheduling and the same-file write table are M2). The
//! gate verdict decides: Allow executes; Deny/Ask/Review become an
//! error tool_result, because headless M1 has no prompter and no
//! reviewer (Review is treated as Ask, Ask as deny).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::kernel::config;
use crate::kernel::gate::{self, GateCtx};
use crate::kernel::hooks::{self, HookCtx, HookEvent, HookSpec};
use crate::kernel::mcp::{self, Supervisor};
use crate::kernel::types::{Decision, PermissionMode, ToolClass, Verdict};
use crate::tools::{self, ImageBlock, ToolCtx};
mod gate_ctx;
#[path = "mcp.rs"]
mod mcp_tool;
mod tool_use;

pub use gate_ctx::{load_gate_ctx, load_gate_ctx_with};
pub use mcp_tool::execute_mcp_tool_use;
pub use tool_use::{ToolResultPayload, execute_tool_use, verdict_error_payload};

#[cfg(test)]
mod tests;
