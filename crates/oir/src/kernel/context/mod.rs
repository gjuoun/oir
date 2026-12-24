//! Context estimation + minimal compaction predicate (owner: OIR-16 / M1-T5, wave 2).
//!
//! M1 stops at estimation: no compaction events and no summarization
//! call (full compression is M2, per brief / answers Q2). The anchor
//! rule follows oi context.zig: the last assistant usage reported by
//! the provider (tokens_in + tokens_out) plus the byte-based estimate
//! of everything after it; otherwise a pure byte-based sum at roughly
//! four bytes per token plus small per-event overhead.

use serde_json::{Value, json};

use crate::kernel::agent;
use crate::kernel::llm::{self, Usage};
use crate::kernel::store::Event;
use crate::kernel::types::kind;

mod compaction;
mod summary;
mod tokens;

pub use compaction::*;
pub use summary::*;
pub use tokens::*;

#[cfg(test)]
mod tests;
