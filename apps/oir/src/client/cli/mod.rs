//! CLI entry (owner: OIR-12 / M1-T1).
//!
//! Hand-written flag parsing + one-shot run entry. Flags override the config layers
//! resolved by kernel::config::load.

mod args;
#[cfg(test)]
#[path = "../../../tests/unit/client/cli/events.rs"]
mod events;
mod interactive;
mod line_edit;
mod markdown;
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
#[path = "../../../tests/unit/client/cli/tests/mod.rs"]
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

pub(crate) use prompt::PromptParts;
pub(crate) use turn::{ensure_session, turn_limits, turn_max_tokens};

/// The current-thread runtime every CLI entry point drives; the error
/// is the shared "failed to start runtime" startup failure text.
pub(crate) fn cli_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("failed to start runtime: {e}"))
}
