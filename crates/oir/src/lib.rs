//! oir — a Rust-native coding agent runtime (port of oi, Zig → Rust).
//!
//! Module layout and design: docs/architecture.md.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

pub mod client;
pub mod kernel;
pub mod tools;
