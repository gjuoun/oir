use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Ctx, Value};
use tokio_util::sync::CancellationToken;

use super::blocks;
use super::bridge::{self, AgentHook, Host, RunSlot, ToolHook};
use super::input_shape;
use super::limits::Limits;
use super::sandbox::{self, job_message};
use super::support::{State, caught_message, format_output};
use crate::tools::ToolOutput;

/// Run `script` (the body of an async function) in a fresh sandbox.
///
/// `// __block.<name>` … `// __end__` regions are lifted out into
/// `<temp_dir>/jun-blocks-<session>/<name>` and the script gets a
/// `const blocks = …;` prefix; extraction warnings are prefixed `[blocks] `
/// ahead of the output. `call_tool` runs one inner `tools.<name>` call as a
/// future; `call_agent` runs one inner `tools.agent(input)` call as a future
/// and settles the Promise with its result. Inner results are returned to the
/// script, never written to the store: only the outer codemode tool_result is.
pub async fn execute(
    script: &str,
    session: &str,
    tools_json: &str,
    limits: &Limits,
    cancel: &CancellationToken,
    call_tool: ToolHook,
    call_agent: AgentHook,
) -> ToolOutput {
    if script.trim().is_empty() {
        return ToolOutput::err("code is required");
    }
    let dir = blocks::dir_for(session);
    let (stripped, blocks, warnings) = blocks::strip(script, &dir);
    let prefix = blocks::materialize(&blocks);
    let script = format!("{prefix}{stripped}");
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
        arg_schemas: input_shape::arg_schemas(tools_json),
    });
    bridge::install(&sandbox.slot, host);
    let result = {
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
                // JSON.parse (the dedicated C parser) instead of an
                // expression eval of the same payload: identical value,
                // no JS grammar work per execute.
                let inject = format!(
                    "globalThis.ALL_TOOLS = Object.freeze(JSON.parse({}));",
                    serde_json::to_string(tools_json).unwrap_or_else(|_| "\"[]\"".to_owned())
                );
                ctx.eval::<Value, _>(inject.as_str())
                    .catch(&ctx)
                    .map_err(caught_message)?;
                run(&ctx, &script).await
            })
            .await;
        let out = match outcome {
            Ok(Ok(())) => {
                let state = state.borrow();
                ToolOutput::ok(format_output(&state.logs, &state.texts))
            }
            Ok(Err(msg)) => error_output(classify(&msg, cancel, deadline.get(), limits.timeout_ms)),
            Err(job) => {
                let msg = job_message(&sandbox.ctx, &job).await;
                error_output(classify(&msg, cancel, deadline.get(), limits.timeout_ms))
            }
        };
        with_warnings(out, &warnings)
    };
    // Return the drained runtime to the pool: the context (and every
    // object the script could reach) is dropped here, so the next
    // execute builds a fresh context on the reused runtime.
    let sandbox::Sandbox { rt, .. } = sandbox;
    sandbox::release_runtime(rt).await;
    result
}

/// Prefix one `[blocks] ` line per extraction warning ahead of the output.
fn with_warnings(mut out: ToolOutput, warnings: &[String]) -> ToolOutput {
    if warnings.is_empty() {
        return out;
    }
    let mut content = String::new();
    for warning in warnings {
        content.push_str("[blocks] ");
        content.push_str(warning);
        content.push('\n');
    }
    content.push_str(&out.content);
    out.content = content;
    out
}

/// The wrapped error string for a failed script run.
fn error_output(message: String) -> ToolOutput {
    ToolOutput::err(message)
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
        "(async () => {{\nconst r = await (async () => {{\n{script}\n}})();\nif (r !== undefined) log(r);\n}})();"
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
