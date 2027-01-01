//! OpenAI-compatible chat completions wire adapter (owner: OIR-14 / M1-T3).

mod build;
mod chat;
mod convert;
mod emit;
mod jsonout;
mod parser;
#[cfg(test)]
#[path = "../../../../tests/unit/kernel/wire/completions/tests/mod.rs"]
mod tests;

pub use build::{build_request, map_finish_reason};
pub use convert::convert_messages;
pub use parser::CompletionsParser;
