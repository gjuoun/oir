//! Anthropic Messages wire adapter (owner: OIR-14 / M1-T3).
//!
//! Minimal Messages support for M1 (answers Q3): request construction
//! without prompt-cache / beta headers; response parsing lives in
//! AnthropicParser (added in plan step 6).

mod block;
mod build;
mod parser;
#[cfg(test)]
mod tests;

pub use build::build_request;
pub use parser::AnthropicParser;

pub const API_VERSION: &str = "2026-10-21";

#[allow(non_upper_case_globals)]
pub const api_version: &str = API_VERSION;
