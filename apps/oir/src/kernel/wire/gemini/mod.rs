//! Google Gemini wire adapter (owner: OIR-24 / M2 wire).
//!
//! generateContent streamed as SSE (streamGenerateContent?alt=sse).
//! Canonical messages become contents; streamed parts are reassembled
//! into StreamDelta/StreamResult. Thought signatures are retained
//! internally only (no replay in this card).

mod build;
mod parser;
#[cfg(test)]
#[path = "../../../../tests/unit/kernel/wire/gemini/tests/mod.rs"]
mod tests;

pub use build::{build_request, clean_schema, convert_contents};
pub use parser::GeminiParser;
