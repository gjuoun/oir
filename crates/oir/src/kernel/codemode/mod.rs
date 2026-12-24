//! Codemode: the model sends the body of an async function and oir runs it
//! inside a fresh quickjs-ng sandbox (OIR-29 / M2-T11).
//!
//! Execution model: `execute` builds a throwaway `Runtime` + `Context`, wires a
//! prelude (text/console/ALL_TOOLS/tools proxy), wraps the user script as
//! `(async () => { ... })()` and drains the promise with `Promise::finish`,
//! so top-level `await` and `return` work and every microtask runs to
//! completion before the sandbox is torn down. Output follows oi's
//! codemode shape: one line per console call, then one →-prefixed line per
//! text()/return value, then a `[codemode: ...]` footer.
//!
//! Ownership: `execute` owns the `Runtime`; the caller's `call_tool` callback
//! (`&mut dyn FnMut`) is borrowed for the whole call. rquickjs hands out a
//! higher-ranked Ctx, so a JS-visible host function must look `'static`; the
//! callback reference is therefore lifetime-erased once (see the SAFETY note
//! in `execute`) — sound because the runtime, and with it every JS function
//! that can reach the erased reference, is dropped before `execute` returns,
//! while the original borrow is still live. All calls stay on the calling
//! thread; the interrupt handler only runs while JS code runs here.
//!
//! Limits: heap cap (`DEFAULT_MEMORY_LIMIT_BYTES`, 64 MiB), wall-clock
//! deadline (`DEFAULT_TIMEOUT_MS`, 60 s) and a `CancellationToken` that
//! interrupts the interpreter between bytecodes. Time spent inside a
//! synchronous host tool call cannot be preempted; the bridge checks the
//! deadline and cancel flag around each inner call instead.

mod exec;
mod limits;
mod support;

#[cfg(test)]
mod tests;

pub use exec::execute;
pub use limits::{DEFAULT_MEMORY_LIMIT_BYTES, DEFAULT_TIMEOUT_MS, Limits};
