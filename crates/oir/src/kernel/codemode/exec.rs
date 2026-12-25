use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Ctx, Value};
use tokio_util::sync::CancellationToken;

use super::bridge::{self, AgentHook, Host, RunSlot, ToolHook};
use super::limits::Limits;
use super::sandbox::{self, job_message};
use super::support::{State, caught_message, format_output};
use crate::tools::ToolOutput;

/// Run `script` (the body of an async function) in a fresh sandbox.
///
/// `call_tool` runs one inner `tools.<name>` call as a future; `call_agent`
/// runs one inner `tools.agent(input)` call as a future and settles the
/// Promise with its result. Inner results are returned to the script, never
/// written to the store: only the outer codemode tool_result is.
pub async fn execute(
    script: &str,
    tools_json: &str,
    limits: &Limits,
    cancel: &CancellationToken,
    call_tool: ToolHook,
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
        limits
            .timeout_ms
            .map(|ms| Instant::now() + Duration::from_millis(ms)),
    ));
    let state = Rc::new(RefCell::new(State::default()));
    let host = Rc::new(Host {
        deadline: deadline.clone(),
        cancel: cancel.clone(),
        timeout_ms: limits.timeout_ms,
        state: state.clone(),
        call_tool,
        call_agent,
    });
    bridge::install(&sandbox.slot, host);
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
                cancel_handler.is_cancelled()
                    || handler_deadline
                        .get()
                        .is_some_and(|deadline| Instant::now() >= deadline)
            })))
            .await;
        let outcome = sandbox
            .ctx
            .async_with(async |ctx: Ctx<'_>| {
                let inject = format!("globalThis.ALL_TOOLS = Object.freeze({tools_json});");
                ctx.eval::<Value, _>(inject.as_str())
                    .catch(&ctx)
                    .map_err(caught_message)?;
                run(&ctx, script).await
            })
            .await;
        match outcome {
            Ok(Ok(())) => {
                let mut state = state.borrow_mut();
                let mut out = ToolOutput::ok(format_output(&state.logs, &state.texts));
                out.images = std::mem::take(&mut state.images);
                out
            }
            Ok(Err(msg)) => error_output(
                classify(&msg, cancel, deadline.get(), limits.timeout_ms),
                &state,
            ),
            Err(job) => {
                let msg = job_message(&sandbox.ctx, &job).await;
                error_output(
                    classify(&msg, cancel, deadline.get(), limits.timeout_ms),
                    &state,
                )
            }
        }
    }
}

/// An error result that still carries the images the script surfaced before
/// it failed (xiaoyi keeps them on the error envelope too).
fn error_output(message: String, state: &Rc<RefCell<State>>) -> ToolOutput {
    let mut out = ToolOutput::err(message);
    out.images = std::mem::take(&mut state.borrow_mut().images);
    out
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

fn classify(
    msg: &str,
    cancel: &CancellationToken,
    deadline: Option<Instant>,
    timeout_ms: Option<u64>,
) -> String {
    let timed_out = timeout_ms.is_some()
        && (deadline.is_some_and(|d| Instant::now() >= d)
            || msg.contains("interrupted")
            || msg.contains("timed out after"));
    if cancel.is_cancelled() {
        "error: cancelled".to_owned()
    } else if timed_out {
        format!(
            "error: timed out after {} ms",
            timeout_ms.unwrap_or_default()
        )
    } else {
        format!("error: {msg}")
    }
}

/// Wrap and evaluate the script in the sandbox's context, awaiting its
/// promise. `'js` is the Ctx lifetime.
async fn run(ctx: &Ctx<'_>, script: &str) -> Result<(), String> {
    let wrapped = format!(
        "(async () => {{\nconst r = await (async () => {{\n{script}\n}})();\nif (r !== undefined && !globalThis.__surfaceReturn(r)) text(r);\n}})();"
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
