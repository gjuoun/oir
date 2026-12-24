use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{CatchResultExt, Context, Ctx, Exception, Function, Runtime, Value};
use serde_json::json;
use tokio_util::sync::CancellationToken;

use super::limits::Limits;
use super::support::{
    Bridge, ErasedCall, PRELUDE, State, all_tools_json, caught_message, expired_message,
    format_output,
};
use crate::tools::ToolOutput;

/// Run `script` (the body of an async function) in a fresh sandbox.
///
/// `call_tool` dispatches one inner `tools.<name>` call; it must apply the
/// permission gate itself (the turn loop passes a closure around
/// `dispatch::execute_tool_use`). Inner results are returned to the script,
/// never written to the store: only the outer codemode tool_result is.
#[allow(unsafe_code)]
pub fn execute(
    script: &str,
    limits: &Limits,
    cancel: &CancellationToken,
    call_tool: &mut dyn FnMut(&str, &serde_json::Value) -> ToolOutput,
) -> ToolOutput {
    if script.trim().is_empty() {
        return ToolOutput::err("code is required");
    }
    let rt = match Runtime::new() {
        Ok(rt) => rt,
        Err(e) => return ToolOutput::err(format!("error: runtime: {e}")),
    };
    rt.set_memory_limit(limits.memory_limit_bytes);
    let deadline = Rc::new(Cell::new(
        Instant::now() + Duration::from_millis(limits.timeout_ms),
    ));
    let handler_deadline = deadline.clone();
    let cancel_handler = cancel.clone();
    rt.set_interrupt_handler(Some(Box::new(move || {
        cancel_handler.is_cancelled() || Instant::now() >= handler_deadline.get()
    })));
    let ctx = match Context::full(&rt) {
        Ok(ctx) => ctx,
        Err(e) => return ToolOutput::err(format!("error: context: {e}")),
    };

    let callback_dyn: &mut dyn FnMut(&str, &serde_json::Value) -> ToolOutput = call_tool;
    // SAFETY: erase the callback's lifetime so a JS Function (which must look
    // 'static to the higher-ranked Ctx inside ctx.with) can reach it. Sound
    // because rt is dropped at the end of this function, taking every JS
    // function holding the erased reference with it, while call_tool's borrow
    // outlives rt; all dereferences happen on this thread inside rt's
    // lifetime. Validated by the /tmp probe in Step 1 of the plan.
    let erased: ErasedCall = unsafe { std::mem::transmute(callback_dyn) };
    let bridge: Bridge = Rc::new(RefCell::new(erased));

    let state = Rc::new(RefCell::new(State::default()));
    let outcome: Result<(), String> = ctx.with(|ctx| {
        run(
            &ctx,
            script,
            limits.timeout_ms,
            cancel,
            &deadline,
            &state,
            &bridge,
        )
    });

    match outcome {
        Ok(()) => {
            let heap = u64::try_from((rt.memory_usage().malloc_size).max(0)).unwrap_or(0);
            let state = state.borrow();
            ToolOutput::ok(format_output(&state.logs, &state.texts, state.calls, heap))
        }
        Err(msg) => {
            // Classification: cancel wins, then the wall-clock deadline (the
            // interrupt surfaces as InternalError: interrupted), then the
            // JS exception itself (name: message).
            let content = if cancel.is_cancelled() {
                "error: cancelled".to_owned()
            } else if Instant::now() >= deadline.get() || msg.contains("interrupted") {
                format!("error: timed out after {} ms", limits.timeout_ms)
            } else {
                format!("error: {msg}")
            };
            ToolOutput::err(content)
        }
    }
}

/// Register the host bridge and run the wrapped script; `'js` is the Ctx
/// lifetime (probe-validated shape: host closures are generic over it).
fn run<'js>(
    ctx: &Ctx<'js>,
    script: &str,
    timeout_ms: u64,
    cancel: &CancellationToken,
    deadline: &Rc<Cell<Instant>>,
    state: &Rc<RefCell<State>>,
    bridge: &Bridge,
) -> Result<(), String> {
    let log_state = state.clone();
    let host_log = Function::new(ctx.clone(), move |line: String| -> rquickjs::Result<()> {
        log_state.borrow_mut().logs.push(line);
        Ok(())
    })
    .map_err(|e| format!("register __host_log: {e}"))?;
    ctx.globals()
        .set("__host_log", host_log)
        .map_err(|e| format!("set __host_log: {e}"))?;

    let text_state = state.clone();
    let host_text = Function::new(ctx.clone(), move |text: String| -> rquickjs::Result<()> {
        text_state.borrow_mut().texts.push(text);
        Ok(())
    })
    .map_err(|e| format!("register __host_text: {e}"))?;
    ctx.globals()
        .set("__host_text", host_text)
        .map_err(|e| format!("set __host_text: {e}"))?;

    let call_state = state.clone();
    let call_bridge = bridge.clone();
    let call_deadline = deadline.clone();
    let call_cancel = cancel.clone();
    let host_call = Function::new(
        ctx.clone(),
        move |ctx: Ctx<'js>, name: String, input_json: String| -> rquickjs::Result<String> {
            if name == "codemode" {
                return Err(Exception::throw_message(
                    &ctx,
                    "codemode cannot call itself",
                ));
            }
            if name == "then" {
                return Err(Exception::throw_message(&ctx, "tools.then is not a tool"));
            }
            if call_cancel.is_cancelled() || Instant::now() >= call_deadline.get() {
                return Err(Exception::throw_message(
                    &ctx,
                    &expired_message(&call_cancel, call_deadline.get(), timeout_ms),
                ));
            }
            let input: serde_json::Value = if input_json.trim().is_empty() {
                json!({})
            } else {
                match serde_json::from_str(&input_json) {
                    Ok(v) => v,
                    Err(e) => {
                        return Err(Exception::throw_message(
                            &ctx,
                            &format!("invalid tool arguments JSON: {e}"),
                        ));
                    }
                }
            };
            call_state.borrow_mut().calls += 1;
            let out = (call_bridge.borrow_mut())(&name, &input);
            if call_cancel.is_cancelled() || Instant::now() >= call_deadline.get() {
                return Err(Exception::throw_message(
                    &ctx,
                    &expired_message(&call_cancel, call_deadline.get(), timeout_ms),
                ));
            }
            if out.is_error {
                return Err(Exception::throw_message(&ctx, &out.content));
            }
            Ok(out.content)
        },
    )
    .map_err(|e| format!("register __host_call: {e}"))?;
    ctx.globals()
        .set("__host_call", host_call)
        .map_err(|e| format!("set __host_call: {e}"))?;

    let prelude = PRELUDE.replace("__TOOLS_JSON__", &all_tools_json());
    ctx.eval::<Value, _>(prelude.as_str())
        .catch(ctx)
        .map_err(caught_message)
        .map_err(|e| format!("prelude: {e}"))?;

    let wrapped = format!(
        "(async () => {{\nconst r = await (async () => {{\n{script}\n}})();\nif (r !== undefined) text(r);\n}})();"
    );
    let value: Value = ctx
        .eval(wrapped.as_str())
        .catch(ctx)
        .map_err(caught_message)?;
    let promise = value
        .as_promise()
        .ok_or_else(|| "script did not evaluate to a promise".to_owned())?;
    promise.finish::<()>().catch(ctx).map_err(caught_message)?;
    Ok(())
}
