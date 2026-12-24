//! OpenAI-compatible chat completions wire adapter (owner: OIR-14 / M1-T3).

mod build;
mod parser;
#[cfg(test)]
mod tests;

pub use build::{build_request, convert_messages, map_finish_reason};
pub use parser::CompletionsParser;
