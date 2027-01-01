//! Lifecycle hooks (oi src/hooks.zig).
//!
//! Six events run at points of the turn loop:
//!
//!   session_start  first turn of a session in this process   {context}
//!   user_prompt    before the model sees a user message      {block, context}
//!   before_tool    before the tool runs                      {deny, input}
//!   after_tool     after a tool ran, before the model sees it {content, append}
//!   stop           when an agent is about to end its turn    {continue}
//!   notification   a turn ended (turn_end)                   (ignored)
//!
//! Each hook gets the event payload as JSON on stdin, with OIR_HOOK_EVENT,
//! OIR_SESSION_ID, OIR_TOOL_NAME, OIR_FILE and OIR_MESSAGE in the
//! environment, and answers with a JSON object of the fields above. Exit
//! status also speaks: 0 is success (stdout that is not JSON becomes
//! context for session_start / user_prompt), 2 blocks — denies the tool,
//! blocks the prompt, or (stop) sends stderr back to the model to keep
//! working — and anything else is reported as a notice and ignored.

mod run;
mod shell;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/hooks/tests/mod.rs"]
mod tests;
mod types;

pub(crate) use crate::tools::truncate_middle;
pub use run::{notify, run_hooks};
#[cfg(test)]
pub use types::clear_started;
pub use types::{
    DEFAULT_TIMEOUT_MS, HookCtx, HookEvent, HookOutcome, HookSpec, MAX_STOP_CONTINUES,
    MAX_TIMEOUT_MS, MIN_TIMEOUT_MS, any, mark_started, matches,
};
