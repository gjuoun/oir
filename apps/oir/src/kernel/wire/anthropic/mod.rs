//! Anthropic Messages wire adapter (owner: OIR-14 / M1-T3).
//!
//! Minimal Messages support for M1 (answers Q3): request construction
//! without prompt-cache / beta headers; response parsing lives in
//! AnthropicParser (added in plan step 6).

mod block;
mod build;
#[cfg(test)]
#[path = "../../../../tests/unit/kernel/wire/anthropic/cache_last_tests.rs"]
mod cache_last_tests;
mod parser;
#[cfg(test)]
#[path = "../../../../tests/unit/kernel/wire/anthropic/tests.rs"]
mod tests;

pub use build::build_request;
pub use parser::AnthropicParser;

pub const API_VERSION: &str = "2026-10-21";
