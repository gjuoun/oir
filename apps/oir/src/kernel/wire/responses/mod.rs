//! OpenAI Responses wire adapter (owner: OIR-24 / M2 wire).
//!
//! Stateless (store=false): canonical messages become Responses input
//! items, streamed events are reassembled into the canonical
//! StreamDelta/StreamResult shape. No reasoning replay (out of scope).

use std::collections::BTreeMap;

use crate::kernel::wire::accum::Accum;

mod build;
mod parser;
#[cfg(test)]
#[path = "../../../../tests/unit/kernel/wire/responses/tests/mod.rs"]
mod tests;

pub use build::{build_request, convert_input};

#[derive(Debug, Default)]
struct Item {
    kind: String,
    call_id: String,
    name: String,
    text: String,
    args: String,
    fallback_text: Option<String>,
    fallback_args: Option<String>,
}

/// Stateful OpenAI Responses SSE parser, keyed by output_index.
#[derive(Debug, Default)]
pub struct ResponsesParser {
    acc: Accum,
    items: BTreeMap<u64, Item>,
    status: Option<String>,
    reason: Option<String>,
    refusal: bool,
}
