//! CLI entry (owner: OIR-12 / M1-T1).
//!
//! Hand-written flag parsing + one-shot run entry. Flags override the config layers
//! resolved by kernel::config::load.

mod args;
#[cfg(test)]
mod events;
mod interactive;
mod onboard;
mod prompt;
mod render;
mod run;
mod serve;
mod session;
mod session_local;
#[cfg(test)]
mod tests;
mod turn;

pub use args::{Cli, Effort, OutputFormat};
pub use run::run;

pub(crate) use prompt::{PromptParts, select_turn_model};
pub(crate) use turn::{ensure_session, turn_limits, turn_max_tokens};
