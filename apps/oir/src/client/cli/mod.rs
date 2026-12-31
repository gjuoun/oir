//! CLI entry (owner: OIR-12 / M1-T1).
//!
//! Hand-written flag parsing + one-shot run entry. Flags override the config layers
//! resolved by kernel::config::load.

mod args;
#[cfg(test)]
mod events;
mod interactive;
mod line_edit;
mod markdown;
mod models;
mod onboard;
mod prompt;
mod render;
mod run;
mod serve;
mod session;
mod session_format;
mod session_local;
mod session_profile;
#[cfg(test)]
mod tests;
mod tool_display;
mod tty_layout;
mod tty_read;
mod turn;
mod ui;
mod user_block;
mod wrap;

pub use args::{Cli, Effort, OutputFormat};
pub use run::run;

pub(crate) use prompt::{PromptParts, select_turn_model};
pub(crate) use turn::{ensure_session, turn_limits, turn_max_tokens};
