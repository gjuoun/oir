use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Ctx, Value};
use serde_json::Value as Json;
use tokio_util::sync::CancellationToken;

use super::bridge::{self, AgentHook, Host, RunSlot};
use super::limits::Limits;
use super::sandbox::{self, job_message};
use super::support::{ErasedCall, State, caught_message, format_output};
use crate::tools::ToolOutput;

/// Run `script` (the body of an async function) in a fresh sandbox.
///
/// `call_tool` dispatches one inner `tools.<name>` call synchronously;
/// `call_agent` runs one inner `tools.agent(input)` call as a future and
/// settles the Promise with its result. Inner results are returned to the
/// script, never written to the store: only the outer codemode tool_result is.
#[allow(unsafe_code)]
pub async fn execute(
    script: &str,
    limits: &Limits,
    cancel: &CancellationToken,
    call_tool: &mut dyn FnMut(&str, &Json) -> ToolOutput,
    call_agent: AgentHook,
) -> ToolOutput {
    if script.trim().is_empty() {
        return ToolOutput::err("code is required");
    }
    let sandbox = match sandbox::take_warm() {
        Some(sandbox) => sandbox,
        None => match sandbox::build().await {
            Ok(sandbox) => sandbox,
            Err(msg) => return ToolOutput::err(msg),
        },
    };
    let deadline = Rc::new(Cell::new(
        Instant::now() + Duration::from_millis(limits.timeout_ms),
    ));
    let state = Rc::new(RefCell::new(State::default()));
    let host = Rc::new(Host {
        deadline: deadline.clone(),
        cancel: cancel.clone(),
        timeout_ms: limits.timeout_ms,
        state: state.clone(),
        call_agent,
    });
    let callback_dyn: &mut dyn FnMut(&str, &Json) -> ToolOutput = call_tool;
    // SAFETY: erase the callback's lifetime so the JS host function (which
    // must look 'static to the higher-ranked Ctx) can reach it. Sound because
    // the run is cleared from the sandbox slot before `execute` returns and
    // the sandbox is dropped with it, while call_tool's borrow outlives the
    // `execute` future; all dereferences happen on this thread inside the
    // sandbox's lifetime. Validated by the /tmp/jun/oir76/probe Step 1 probe.
    let erased: ErasedCall = unsafe { std::mem::transmute(callback_dyn) };
    bridge::install(&sandbox.slot, host, erased);
    {
        let _active = ActiveGuard {
            slot: &sandbox.slot,
        };
        sandbox.rt.set_memory_limit(limits.memory_limit_bytes).await;
        let handler_deadline = deadline.clone();
        let cancel_handler = cancel.clone();
        sandbox
            .rt
            .set_interrupt_handler(Some(Box::new(move || {
                cancel_handler.is_cancelled() || Instant::now() >= handler_deadline.get()
            })))
            .await;
        let outcome = sandbox
            .ctx
            .async_with(async |ctx: Ctx<'_>| run(&ctx, script).await)
            .await;
        match outcome {
            Ok(Ok(())) => {
                let heap =
                    u64::try_from(sandbox.rt.memory_usage().await.malloc_size.max(0)).unwrap_or(0);
                let state = state.borrow();
                ToolOutput::ok(format_output(&state.logs, &state.texts, state.calls, heap))
            }
            Ok(Err(msg)) => {
                ToolOutput::err(classify(&msg, cancel, deadline.get(), limits.timeout_ms))
            }
            Err(job) => {
                let msg = job_message(&sandbox.ctx, &job).await;
                ToolOutput::err(classify(&msg, cancel, deadline.get(), limits.timeout_ms))
            }
        }
    }
}

/// Clears the sandbox's active run before the sandbox is dropped, on every
/// return path (including a cancelled execute future).
struct ActiveGuard<'a> {
    slot: &'a RunSlot,
}

impl Drop for ActiveGuard<'_> {
    fn drop(&mut self) {
        bridge::clear(self.slot);
    }
}

fn classify(msg: &str, cancel: &CancellationToken, deadline: Instant, timeout_ms: u64) -> String {
    if cancel.is_cancelled() {
        "error: cancelled".to_owned()
    } else if Instant::now() >= deadline
        || msg.contains("interrupted")
        || msg.contains("timed out after")
    {
        format!("error: timed out after {timeout_ms} ms")
    } else {
        format!("error: {msg}")
    }
}

/// Wrap and evaluate the script in the sandbox's context, awaiting its
/// promise. `'js` is the Ctx lifetime.
async fn run(ctx: &Ctx<'_>, script: &str) -> Result<(), String> {
    let wrapped = format!(
        "(async () => {{\nconst r = await (async () => {{\n{script}\n}})();\nif (r !== undefined) text(r);\n}})();"
    );
    let value: Value = ctx
        .eval(wrapped.as_str())
        .catch(ctx)
        .map_err(caught_message)?;
    let promise = value
        .as_promise()
        .cloned()
        .ok_or_else(|| "script did not evaluate to a promise".to_owned())?;
    promise
        .into_future::<()>()
        .await
        .catch(ctx)
        .map_err(caught_message)?;
    Ok(())
}
