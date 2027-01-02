//! Codemode: the model sends the body of an async function and oir runs it
//! inside a fresh quickjs-ng sandbox (OIR-29 / M2-T11, OIR-76).
//!
//! Execution model: `execute` takes a pooled async `Runtime`
//! (returned after the run, see `sandbox::release_runtime`) plus a
//! throwaway `AsyncContext`, wires a prelude (log, api.get/api.search host lookup and tools proxy),
//! wraps the user script as `(async () => { ... })()` and awaits the
//! resulting promise, so top-level `await` and `return` work and every
//! microtask runs to completion before the sandbox is torn down. Output:
//! `log(..)` renders XML `<log>` blocks (one tag per key).
//!
//! Host bridge: ordinary `tools.<name>` calls and the agent tools both
//! return Promises backed by async host bridges (`__host_call` /
//! `__host_agent`) so a script can `await` them (or run several with
//! `Promise.all`); a long inner tool call awaits on the runtime instead of
//! blocking other sessions. Time spent waiting on an async agent call is
//! added back to the script deadline (when one is set), while CPU-bound JS
//! is interrupted by the interrupt handler when cancel fires or the
//! deadline passes.
//!
//! Ownership: `execute` owns the `Runtime`; the tool and agent hooks are
//! owned `Rc` closures, so no borrow crosses an await point; shared state
//! uses short `RefCell` borrows.
//!
//! Limits: heap cap (`DEFAULT_MEMORY_LIMIT_BYTES`, 64 MiB), no wall-clock
//! deadline by default (`Limits.timeout_ms: None`; `Some(ms)` restores the
//! deadline + interrupt behaviour) and a `CancellationToken` that interrupts
//! the interpreter between bytecodes; the bridge also checks the deadline
//! (when set) and cancel flag around each inner call.

mod blocks;
mod bridge;
mod declare;
mod declare_types;
mod exec;
mod input_shape;
mod limits;
mod sandbox;
mod support;
pub(crate) mod tool_spec;
mod tool_text;

#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/api_tests.rs"]
mod api_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/async_tests.rs"]
mod async_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/blocks_tests.rs"]
mod blocks_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/log_tests.rs"]
mod log_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/tests.rs"]
mod tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/tool_cases_tests.rs"]
mod tool_cases_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/tool_corpus_tests.rs"]
mod tool_corpus_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/tool_lookup_tests.rs"]
mod tool_lookup_tests;
#[cfg(test)]
#[path = "../../../tests/unit/kernel/codemode/tool_oracle_tests.rs"]
mod tool_oracle_tests;

pub use bridge::{AgentFuture, AgentHook, ToolFuture, ToolHook};
pub(crate) use declare::BLOCKS_NOTE;
pub use exec::execute;
pub use limits::{DEFAULT_MEMORY_LIMIT_BYTES, Limits};
#[cfg(test)]
pub(crate) use sandbox::warm;
pub(crate) use tool_text::short_description;

/// Test hook dispatching inner tools through the real async tool layer.
#[cfg(test)]
pub(crate) fn tool_hook(ctx: crate::tools::ToolCtx) -> ToolHook {
    std::rc::Rc::new(move |name: &str, input: &serde_json::Value| {
        let name = name.to_owned();
        let input = input.clone();
        let ctx = ctx.clone();
        Box::pin(async move { crate::tools::execute(&name, &input, &ctx).await })
    })
}

/// Test hook that panics when a script makes an inner tool call.
#[cfg(test)]
pub(crate) fn no_tool_calls() -> ToolHook {
    std::rc::Rc::new(|name: &str, _input: &serde_json::Value| {
        panic!("no inner tool call expected, got {name}")
    })
}

/// Run a script with default limits/cancel (codemode test helper).
#[cfg(test)]
pub(crate) async fn run_script(
    script: &str,
    defs: &[crate::kernel::llm::ToolDef],
    call_tool: ToolHook,
    call_agent: AgentHook,
) -> crate::tools::ToolOutput {
    execute(
        script,
        "default",
        defs,
        &Limits::default(),
        &tokio_util::sync::CancellationToken::new(),
        call_tool,
        call_agent,
    )
    .await
}

/// Rejection hook used before real inner agent spawning is wired in:
/// matches `tools::execute("agent_prompt", ...)`'s direct-call error.
pub fn unavailable_agent() -> AgentHook {
    std::rc::Rc::new(|_name: &str, _input: &serde_json::Value| {
        Box::pin(async { crate::tools::ToolOutput::err(bridge::AGENT_DIRECT_ERROR) })
    })
}
