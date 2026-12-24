//! CLI entry (owner: OIR-12 / M1-T1).
//!
//! clap flag parsing + one-shot run entry. Flags override the config layers
//! resolved by kernel::config::load.

mod args;
#[cfg(test)]
mod events;
mod prompt;
mod render;
mod run;
#[cfg(test)]
mod tests;
mod turn;

pub use args::{Cli, Effort, OutputFormat};
pub use run::run;

pub(crate) use prompt::{PromptParts, load_command_set, prepare_command_prompt, select_turn_model};
pub(crate) use run::{load_skills, prompt_section_for};
pub(crate) use turn::{ensure_session, limit_params, turn_limits};
