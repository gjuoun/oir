//! Host bridges for one codemode sandbox: the synchronous `__host_call`
//! fast path for ordinary tools and the async `__host_agent` path whose
//! Promise settles when the inner agent call finishes. The async path
//! extends the script's wall-clock deadline by the time it waited on the
//! agent, so pending children do not eat the script budget.
//!
//! A sandbox's bridge functions are registered once when the sandbox is
//! built; each `execute` installs its run (host handles + synchronous tool
//! callback) into the shared slot, and the JS functions read that slot at
//! call time. That lets a pre-built pristine sandbox serve a later call
//! without recompiling the prelude, while concurrent calls each build
//! their own sandbox (slots are never shared between live executions).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Instant;

use rquickjs::function::Async;
use rquickjs::{Ctx, Exception, Function};
use serde_json::{Value as Json, json};
use tokio_util::sync::CancellationToken;

use super::support::{ErasedCall, State, expired_message};
use crate::tools::ToolOutput;

/// Future returned by an async inner agent call.
pub type AgentFuture = Pin<Box<dyn Future<Output = ToolOutput> + 'static>>;
/// Host hook running one `tools.agent(input)` call from a script.
pub type AgentHook = Rc<dyn Fn(&Json) -> AgentFuture>;

/// State shared with both host bridges (deadline, cancel, call counter,
/// async agent hook). Owned clones only: nothing borrows the caller across
/// an await point.
pub(super) struct Host {
    pub(super) deadline: Rc<Cell<Instant>>,
    pub(super) cancel: CancellationToken,
    pub(super) timeout_ms: u64,
    pub(super) state: Rc<RefCell<State>>,
    pub(super) call_agent: AgentHook,
}

impl Host {
    fn snapshot(&self) -> Rc<Self> {
        Rc::new(Self {
            deadline: self.deadline.clone(),
            cancel: self.cancel.clone(),
            timeout_ms: self.timeout_ms,
            state: self.state.clone(),
            call_agent: self.call_agent.clone(),
        })
    }
}

/// One active `execute` on a sandbox: the host handles plus the erased
/// synchronous tool callback. Installed per run, cleared when it ends.
pub(super) struct Run {
    host: Rc<Host>,
    call_tool: RefCell<ErasedCall>,
}

/// Per-sandbox slot naming the active run (None while idle).
pub(super) type RunSlot = Rc<RefCell<Option<Rc<Run>>>>;

pub(super) fn new_slot() -> RunSlot {
    Rc::new(RefCell::new(None))
}

/// Install the run for this execute on the sandbox's slot.
pub(super) fn install(slot: &RunSlot, host: Rc<Host>, call_tool: ErasedCall) {
    *slot.borrow_mut() = Some(Rc::new(Run {
        host,
        call_tool: RefCell::new(call_tool),
    }));
}

/// Clear the slot when the execute ends (also clears a dropped run).
pub(super) fn clear(slot: &RunSlot) {
    *slot.borrow_mut() = None;
}

fn active(slot: &RunSlot) -> Option<Rc<Run>> {
    slot.borrow().clone()
}

/// Register the log/text/call/agent host functions on a fresh context.
pub(super) fn register_all(ctx: &Ctx<'_>, slot: &RunSlot) -> Result<(), String> {
    let log_slot = slot.clone();
    let host_log = Function::new(ctx.clone(), move |line: String| -> rquickjs::Result<()> {
        if let Some(run) = active(&log_slot) {
            run.host.state.borrow_mut().logs.push(line);
        }
        Ok(())
    })
    .map_err(|e| format!("register __host_log: {e}"))?;
    ctx.globals()
        .set("__host_log", host_log)
        .map_err(|e| format!("set __host_log: {e}"))?;

    let text_slot = slot.clone();
    let host_text = Function::new(ctx.clone(), move |text: String| -> rquickjs::Result<()> {
        if let Some(run) = active(&text_slot) {
            run.host.state.borrow_mut().texts.push(text);
        }
        Ok(())
    })
    .map_err(|e| format!("register __host_text: {e}"))?;
    ctx.globals()
        .set("__host_text", host_text)
        .map_err(|e| format!("set __host_text: {e}"))?;

    register_call(ctx, slot)?;
    register_agent(ctx, slot)
}

/// Register `__host_call(name, inputJson)`: the synchronous bridge used
/// by ordinary tools. Throws a JS exception on expiry/cancel or error.
fn register_call<'js>(ctx: &Ctx<'js>, slot: &RunSlot) -> Result<(), String> {
    let slot = slot.clone();
    let call = Function::new(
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
            if name == "agent" {
                return Err(Exception::throw_message(&ctx, AGENT_DIRECT_ERROR));
            }
            let Some(run) = active(&slot) else {
                return Err(Exception::throw_message(
                    &ctx,
                    "codemode sandbox is not active",
                ));
            };
            let host = &run.host;
            if expired(host) {
                return Err(Exception::throw_message(
                    &ctx,
                    &expired_message(&host.cancel, host.deadline.get(), host.timeout_ms),
                ));
            }
            let input: Json = if input_json.trim().is_empty() {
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
            host.state.borrow_mut().calls += 1;
            let out = {
                let mut cb = run.call_tool.borrow_mut();
                let f: &mut dyn FnMut(&str, &Json) -> ToolOutput = &mut **cb;
                f(&name, &input)
            };
            if expired(host) {
                return Err(Exception::throw_message(
                    &ctx,
                    &expired_message(&host.cancel, host.deadline.get(), host.timeout_ms),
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
        .set("__host_call", call)
        .map_err(|e| format!("set __host_call: {e}"))
}

/// Register `__host_agent(inputJson) -> Promise<string>`: resolves to a
/// JSON envelope `{"content": ...}` or `{"error": ...}`; the prelude turns
/// the error envelope into a rejected Promise with the exact message.
fn register_agent(ctx: &Ctx<'_>, slot: &RunSlot) -> Result<(), String> {
    let slot = slot.clone();
    let agent = Function::new(
        ctx.clone(),
        Async(move |input_json: String| {
            let host = active(&slot).map(|run| run.host.snapshot());
            async move {
                let out = match host {
                    Some(host) => invoke_agent(&host, &input_json).await,
                    None => json!({ "error": "codemode sandbox is not active" }).to_string(),
                };
                Ok::<String, rquickjs::Error>(out)
            }
        }),
    )
    .map_err(|e| format!("register __host_agent: {e}"))?;
    ctx.globals()
        .set("__host_agent", agent)
        .map_err(|e| format!("set __host_agent: {e}"))
}

fn expired(host: &Host) -> bool {
    host.cancel.is_cancelled() || Instant::now() >= host.deadline.get()
}

async fn invoke_agent(host: &Host, input_json: &str) -> String {
    let error = |msg: String| json!({ "error": msg }).to_string();
    if expired(host) {
        return error(expired_message(
            &host.cancel,
            host.deadline.get(),
            host.timeout_ms,
        ));
    }
    let input: Json = if input_json.trim().is_empty() {
        json!({})
    } else {
        match serde_json::from_str(input_json) {
            Ok(v) => v,
            Err(e) => return error(format!("invalid tool arguments JSON: {e}")),
        }
    };
    host.state.borrow_mut().calls += 1;
    let started = Instant::now();
    let out = (host.call_agent)(&input).await;
    // Waiting on the child does not consume the script's own budget.
    host.deadline.set(host.deadline.get() + started.elapsed());
    if expired(host) {
        return error(expired_message(
            &host.cancel,
            host.deadline.get(),
            host.timeout_ms,
        ));
    }
    if out.is_error {
        error(out.content)
    } else {
        json!({ "content": out.content }).to_string()
    }
}

/// Exact message `tools::execute("agent")` returns for a direct call.
pub(super) const AGENT_DIRECT_ERROR: &str = "the agent tool runs through the turn loop (it spawns a child session); it cannot run as a direct tool call";
