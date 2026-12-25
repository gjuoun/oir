//! Codemode: the model sends the body of an async function and oir runs it
//! inside a fresh quickjs-ng sandbox (OIR-29 / M2-T11, OIR-76).
//!
//! Execution model: `execute` builds a throwaway async `Runtime` +
//! `AsyncContext`, wires a prelude (text/console/ALL_TOOLS/tools proxy),
//! wraps the user script as `(async () => { ... })()` and awaits the
//! resulting promise, so top-level `await` and `return` work and every
//! microtask runs to completion before the sandbox is torn down. Output
//! follows oi's codemode shape: one line per console call, then one
//! →-prefixed line per text()/return value, then a `[codemode: ...]` footer.
//!
//! Host bridge: ordinary `tools.<name>` calls stay on a synchronous
//! callback (`__host_call`); `tools.agent(input)` returns a Promise backed
//! by the async `__host_agent` bridge so a script can `await` it (or run
//! several with `Promise.all`). Time spent waiting on an async host call
//! is added back to the script deadline, while CPU-bound JS is interrupted
//! by the interrupt handler when cancel fires or the deadline passes.
//!
//! Ownership: `execute` owns the `Runtime`; the caller's sync `call_tool`
//! callback (`&mut dyn FnMut`) is lifetime-erased once (see the SAFETY note
//! in `exec::run`) — sound because the runtime, and with it every JS
//! function that can reach the erased reference, is dropped before
//! `execute` returns. The async agent hook is an owned `Rc` closure, so no
//! borrow crosses an await point; shared state uses short `RefCell` borrows.
//!
//! Limits: heap cap (`DEFAULT_MEMORY_LIMIT_BYTES`, 64 MiB), wall-clock
//! deadline (`DEFAULT_TIMEOUT_MS`, 60 s) and a `CancellationToken` that
//! interrupts the interpreter between bytecodes. Time spent inside a
//! synchronous host tool call cannot be preempted; the bridge checks the
//! deadline and cancel flag around each inner call instead.

mod bridge;
mod exec;
mod limits;
mod sandbox;
mod support;

#[cfg(test)]
mod async_tests;
#[cfg(test)]
mod tests;

pub use bridge::{AgentFuture, AgentHook};
pub use exec::execute;
pub use limits::{DEFAULT_MEMORY_LIMIT_BYTES, DEFAULT_TIMEOUT_MS, Limits};
pub(crate) use sandbox::warm;

/// Rejection hook used before real inner agent spawning is wired in:
/// matches `tools::execute("agent", ...)`'s direct-call error.
pub fn unavailable_agent() -> AgentHook {
    std::rc::Rc::new(|_input: &serde_json::Value| {
        Box::pin(async { crate::tools::ToolOutput::err(bridge::AGENT_DIRECT_ERROR) })
    })
}
