//! Tool dispatch: resolve -> execute -> tool_result (owner: OIR-16 / M1-T5, wave 2).
//!
//! One call at a time, in the model's tool_use order (answers Q1:
//! parallel scheduling and the same-file write table are M2). The
//! There is no permission gate (OIR-90): every resolved tool call executes;
//! before_tool hooks may still deny or rewrite a call.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::kernel::hooks::{self, HookCtx, HookEvent, HookSpec};
use crate::kernel::mcp::{self, Supervisor};
use crate::tools::{self, ImageBlock, ToolCtx};
#[path = "mcp.rs"]
mod mcp_tool;
mod tool_use;

pub use mcp_tool::execute_mcp_tool_use;
pub use tool_use::{ToolResultPayload, execute_tool_use};

#[cfg(test)]
#[path = "../../../tests/unit/kernel/dispatch/tests/mod.rs"]
mod tests;
