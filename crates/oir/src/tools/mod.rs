//! Built-in tools: registry, JSON schemas, execution (owner: OIR-15 / M1-T4).
//!
//! Public API:
//! - [`specs`]: the four built-in tool specs in the stable order
//!   `read`, `write`, `edit`, `bash`.
//! - [`execute`]: dispatch a tool call by name against a [`ToolCtx`].
//! - [`ToolSpec`], [`ToolOutput`], [`FileChange`], [`ToolCtx`]: the plain
//!   data shared with the rest of the kernel.
//!
//! `execute` is side-effect free apart from the tools themselves: it does not
//! //! this module behind the dispatch loop.

mod exec;
pub mod files;
mod output;
pub mod shell;
mod specs;
mod types;

#[cfg(test)]
mod tests;

pub use exec::execute;
pub(crate) use output::spill_if_needed;
pub use specs::{spec_refs, specs};
pub use types::{FileChange, ImageBlock, MAX_OUTPUT, ToolCtx, ToolOutput, ToolSpec};
