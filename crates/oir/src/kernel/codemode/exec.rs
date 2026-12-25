use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Ctx, Function, Value};
use serde_json::Value as Json;
use tokio_util::sync::CancellationToken;

use super::bridge::{self, AgentHook, Host};
use super::limits::Limits;
use super::support::{
    Bridge, ErasedCall, PRELUDE, State, all_tools_json, caught_message, format_output,
};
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
    let rt = match AsyncRuntime::new() {
        Ok(rt) => rt,
        Err(e) => return ToolOutput::err(format!("error: runtime: {e}")),
    };
    rt.set_memory_limit(limits.memory_limit_bytes).await;
    let deadline = Rc::new(Cell::new(
        Instant::now() + Duration::from_millis(limits.timeout_ms),
    ));
    let handler_deadline = deadline.clone();
    let cancel_handler = cancel.clone();
    rt.set_interrupt_handler(Some(Box::new(move || {
        cancel_handler.is_cancelled() || Instant::now() >= handler_deadline.get()
    })))
    .await;
    let ctx = match AsyncContext::full(&rt).await {
        Ok(ctx) => ctx,
        Err(e) => return ToolOutput::err(format!("error: context: {e}")),
    };

    let state = Rc::new(RefCell::new(State::default()));
    let host = Rc::new(Host {
        deadline: deadline.clone(),
        cancel: cancel.clone(),
        timeout_ms: limits.timeout_ms,
        state: state.clone(),
        call_agent,
    });

    let outcome = ctx
        .async_with(async |ctx: Ctx<'_>| run(&ctx, script, &host, call_tool).await)
        .await;

    match outcome {
        Ok(Ok(())) => {
            let heap = u64::try_from(rt.memory_usage().await.malloc_size.max(0)).unwrap_or(0);
            let state = state.borrow();
            ToolOutput::ok(format_output(&state.logs, &state.texts, state.calls, heap))
        }
        Ok(Err(msg)) => ToolOutput::err(classify(&msg, cancel, deadline.get(), limits.timeout_ms)),
        Err(job) => {
            let msg = job_message(&ctx, &job).await;
            ToolOutput::err(classify(&msg, cancel, deadline.get(), limits.timeout_ms))
        }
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

async fn job_message(ctx: &AsyncContext, job: &rquickjs::JobError) -> String {
    ctx.with(|ctx| {
        let Ok(v) = job.into_value(&ctx) else {
            return String::new();
        };
        let Some(obj) = v.as_object() else {
            return String::new();
        };
        let msg: Option<String> = obj.get("message").ok();
        let name: Option<String> = obj.get("name").ok();
        match (name, msg) {
            (Some(name), Some(msg)) => format!("{name}: {msg}"),
            (None, Some(msg)) => format!("Error: {msg}"),
            _ => String::new(),
        }
    })
    .await
}

/// Register the host bridges and run the wrapped script. `'js` is the Ctx
/// lifetime (host closures are generic over it).
#[allow(unsafe_code)]
async fn run<'js>(
    ctx: &Ctx<'js>,
    script: &str,
    host: &Rc<Host>,
    call_tool: &mut dyn FnMut(&str, &Json) -> ToolOutput,
) -> Result<(), String> {
    let log_state = host.state.clone();
    let host_log = Function::new(ctx.clone(), move |line: String| -> rquickjs::Result<()> {
        log_state.borrow_mut().logs.push(line);
        Ok(())
    })
    .map_err(|e| format!("register __host_log: {e}"))?;
    ctx.globals()
        .set("__host_log", host_log)
        .map_err(|e| format!("set __host_log: {e}"))?;

    let text_state = host.state.clone();
    let host_text = Function::new(ctx.clone(), move |text: String| -> rquickjs::Result<()> {
        text_state.borrow_mut().texts.push(text);
        Ok(())
    })
    .map_err(|e| format!("register __host_text: {e}"))?;
    ctx.globals()
        .set("__host_text", host_text)
        .map_err(|e| format!("set __host_text: {e}"))?;

    let callback_dyn: &mut dyn FnMut(&str, &Json) -> ToolOutput = call_tool;
    // SAFETY: erase the callback's lifetime so the JS host function (which
    // must look 'static to the higher-ranked Ctx) can reach it. Sound because
    // rt is dropped at the end of `execute`, taking every JS function holding
    // the erased reference with it, while call_tool's borrow outlives the
    // `execute` future; all dereferences happen on this thread inside rt's
    // lifetime. Validated by the /tmp/jun/oir76/probe Step 1 probe.
    let erased: ErasedCall = unsafe { std::mem::transmute(callback_dyn) };
    let bridge: Bridge = Rc::new(RefCell::new(erased));
    bridge::register_call(ctx, host.clone(), bridge)?;
    bridge::register_agent(ctx, host.clone())?;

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
        .cloned()
        .ok_or_else(|| "script did not evaluate to a promise".to_owned())?;
    promise
        .into_future::<()>()
        .await
        .catch(ctx)
        .map_err(caught_message)?;
    Ok(())
}
