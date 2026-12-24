//! CLI entry (owner: OIR-12 / M1-T1).
//!
//! clap flag parsing + one-shot run entry. Flags override the config layers
//! resolved by `kernel::config::load`. `-p/--print` calls the local `run_once`
//! seam; wave 2 replaces it with `kernel::turn`.

mod args;
mod events;
mod prompt;
mod run;
#[cfg(test)]
mod tests;
mod turn;

pub use args::{Cli, Effort, OutputFormat};
pub use run::run;
