//! Real-subprocess e2e for OIR-46 config binding: spawn the built oir
//! binary against a local mock provider and assert every parsed config key
//! changes observable behavior.

#![cfg_attr(test, allow(clippy::unwrap_used, clippy::expect_used, clippy::panic))]
#![cfg_attr(test, allow(clippy::todo, clippy::unimplemented, clippy::dbg_macro))]
#![cfg_attr(test, allow(clippy::mem_forget))]

mod affinity;
mod bash;
mod cache_retention;
mod codemode;
mod mock;
mod models;
mod read_image;
mod removed;
mod subagent;
mod subagent_default;
mod turn;
mod wire;
