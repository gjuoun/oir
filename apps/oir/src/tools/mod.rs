//! Built-in tools: registry, JSON schemas, execution (owner: OIR-15 / M1-T4).
//!
//! Public API:
//! - [`specs`]: the 12 built-in tool specs in the stable order read,
//!   media_read, write, edit, bash, job_list, job_status, job_kill,
//!   agent_prompt, agent_steer, agent_kill, codemode (the job_* and agent_*
//!   groups plus codemode are dispatched by the turn loop; peer_* specs are
//!   declared per turn).
//! - [`execute`]: dispatch a tool call by name against a [`ToolCtx`].
//! - [`ToolSpec`], [`ToolOutput`], [`FileChange`], [`ToolCtx`]: the plain
//!   data shared with the rest of the kernel.
//!
//! `execute` is side-effect free apart from the tools themselves: it does not
//! touch the store; the turn loop appends tool_result events around the
//! dispatch loop.

mod exec;
pub mod files;
mod output;
pub mod shell;
mod specs;
mod types;

#[cfg(test)]
#[path = "../../tests/unit/tools/tests/mod.rs"]
mod tests;

pub use exec::execute;
pub(crate) use output::{
    preview, retain_policy, sanitize_tool_name, spill_if_needed, spill_note, truncate_middle,
};
pub use specs::{spec_refs, specs};
pub use types::{FileChange, ImageBlock, MAX_OUTPUT, ToolCtx, ToolOutput, ToolSpec};
