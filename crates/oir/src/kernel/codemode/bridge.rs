//! Host bridges for one codemode sandbox: the async __host_call bridge for
//! ordinary tools and the async __host_agent path whose Promise settles
//! when the inner agent call finishes. Both return Promise results: ordinary
//! tools resolve to a JSON envelope {"content": ...} or {"error": ...},
//! and the prelude unwraps it. Awaiting a host tool leaves the runtime free
//! for other sessions (a long bash no longer blocks the event loop).
//!
//! A sandbox's bridge functions are registered once when the sandbox is
//! built; each execute installs its run (host handles + tool/agent hooks)
//! into the shared slot, and the JS functions read that slot at call time.
//! That lets a pre-built pristine sandbox serve a later call without
//! recompiling the prelude, while concurrent calls each build their own
//! sandbox (slots are never shared between live executions).

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::time::Instant;

use rquickjs::function::Async;
use rquickjs::{Ctx, Function};
use serde_json::{Value as Json, json};
use tokio_util::sync::CancellationToken;

use super::support::{State, expired_message};
use crate::tools::ToolOutput;

/// Future returned by an async inner agent call.
pub type AgentFuture = Pin<Box<dyn Future<Output = ToolOutput> + 'static>>;
/// Host hook running one tools.agent(input) call from a script.
pub type AgentHook = Rc<dyn Fn(&Json) -> AgentFuture>;
/// Future returned by an async inner ordinary tool call.
pub type ToolFuture = Pin<Box<dyn Future<Output = ToolOutput> + 'static>>;
/// Host hook running one tools.<name>(input) call from a script.
pub type ToolHook = Rc<dyn Fn(&str, &Json) -> ToolFuture>;

/// State shared with both host bridges (deadline, cancel, call counter,
/// async tool/agent hooks). Owned clones only: nothing borrows the caller
/// across an await point.
pub(super) struct Host {
    pub(super) deadline: Rc<Cell<Option<Instant>>>,
    pub(super) cancel: CancellationToken,
    pub(super) timeout_ms: Option<u64>,
    pub(super) state: Rc<RefCell<State>>,
    pub(super) call_tool: ToolHook,
    pub(super) call_agent: AgentHook,
}

impl Host {
    fn snapshot(&self) -> Rc<Self> {
        Rc::new(Self {
            deadline: self.deadline.clone(),
            cancel: self.cancel.clone(),
            timeout_ms: self.timeout_ms,
            state: self.state.clone(),
            call_tool: self.call_tool.clone(),
            call_agent: self.call_agent.clone(),
        })
    }
}

/// Per-sandbox slot naming the active run (None while idle).
pub(super) type RunSlot = Rc<RefCell<Option<Rc<Host>>>>;

pub(super) fn new_slot() -> RunSlot {
    Rc::new(RefCell::new(None))
}

/// Install the run for this execute on the sandbox's slot.
pub(super) fn install(slot: &RunSlot, host: Rc<Host>) {
    *slot.borrow_mut() = Some(host);
}

/// Clear the slot when the execute ends (also clears a dropped run).
pub(super) fn clear(slot: &RunSlot) {
    *slot.borrow_mut() = None;
}

fn active(slot: &RunSlot) -> Option<Rc<Host>> {
    slot.borrow().clone()
}

/// Register the log/text/call/agent host functions on a fresh context.
pub(super) fn register_all(ctx: &Ctx<'_>, slot: &RunSlot) -> Result<(), String> {
    let log_slot = slot.clone();
    let host_log = Function::new(ctx.clone(), move |line: String| -> rquickjs::Result<()> {
        if let Some(host) = active(&log_slot) {
            host.state.borrow_mut().logs.push(line);
        }
        Ok(())
    })
    .map_err(|e| format!("register __host_log: {e}"))?;
    ctx.globals()
        .set("__host_log", host_log)
        .map_err(|e| format!("set __host_log: {e}"))?;

    let text_slot = slot.clone();
    let host_text = Function::new(ctx.clone(), move |text: String| -> rquickjs::Result<()> {
        if let Some(host) = active(&text_slot) {
            host.state.borrow_mut().texts.push(text);
        }
        Ok(())
    })
    .map_err(|e| format!("register __host_text: {e}"))?;
    ctx.globals()
        .set("__host_text", host_text)
        .map_err(|e| format!("set __host_text: {e}"))?;

    register_image(ctx, slot)?;
    register_call(ctx, slot)?;
    register_agent(ctx, slot)
}

/// Register __host_image(json): push the validated images in a JSON array
/// of {"media_type","data"} (or {"mimeType","data"}) onto the run's state.
/// Invalid payloads and entries are skipped, never thrown into the script.
fn register_image(ctx: &Ctx<'_>, slot: &RunSlot) -> Result<(), String> {
    let image_slot = slot.clone();
    let host_image = Function::new(
        ctx.clone(),
        move |payload: String| -> rquickjs::Result<()> {
            if let Some(host) = active(&image_slot) {
                super::support::push_images(&mut host.state.borrow_mut(), &payload);
            }
            Ok(())
        },
    )
    .map_err(|e| format!("register __host_image: {e}"))?;
    ctx.globals()
        .set("__host_image", host_image)
        .map_err(|e| format!("set __host_image: {e}"))
}

fn error_envelope(msg: &str) -> String {
    json!({ "error": msg }).to_string()
}

/// Success envelope {"content": ...}, plus "images" only when the tool
/// produced images (the no-image shape stays exactly as before).
fn success_envelope(out: &ToolOutput) -> String {
    if out.images.is_empty() {
        json!({ "content": out.content }).to_string()
    } else {
        let images: Vec<Json> = out
            .images
            .iter()
            .map(|image| json!({ "media_type": image.media_type, "data": image.data }))
            .collect();
        json!({ "content": out.content, "images": images }).to_string()
    }
}

/// Register __host_call(name, inputJson) -> Promise<string>: resolves to a
/// JSON envelope {"content": ...} or {"error": ...}; the prelude throws
/// on the error envelope.
fn register_call(ctx: &Ctx<'_>, slot: &RunSlot) -> Result<(), String> {
    let slot = slot.clone();
    let call = Function::new(
        ctx.clone(),
        Async(move |name: String, input_json: String| {
            let host = active(&slot);
            async move {
                match host {
                    Some(host) => invoke_tool(&host, &name, &input_json).await,
                    None => error_envelope("codemode sandbox is not active"),
                }
            }
        }),
    )
    .map_err(|e| format!("register __host_call: {e}"))?;
    ctx.globals()
        .set("__host_call", call)
        .map_err(|e| format!("set __host_call: {e}"))
}

async fn invoke_tool(host: &Host, name: &str, input_json: &str) -> String {
    if name == "codemode" {
        return error_envelope("codemode cannot call itself");
    }
    if name == "then" {
        return error_envelope("tools.then is not a tool");
    }
    if name == "agent" {
        return error_envelope(AGENT_DIRECT_ERROR);
    }
    if expired(host) {
        return error_envelope(&expired_message(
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
            Err(e) => return error_envelope(&format!("invalid tool arguments JSON: {e}")),
        }
    };
    let out = (host.call_tool)(name, &input).await;
    if expired(host) {
        return error_envelope(&expired_message(
            &host.cancel,
            host.deadline.get(),
            host.timeout_ms,
        ));
    }
    if out.is_error {
        error_envelope(&out.content)
    } else {
        success_envelope(&out)
    }
}

/// Register __host_agent(inputJson) -> Promise<string>: resolves to a
/// JSON envelope {"content": ...} or {"error": ...}; the prelude turns
/// the error envelope into a rejected Promise with the exact message.
fn register_agent(ctx: &Ctx<'_>, slot: &RunSlot) -> Result<(), String> {
    let slot = slot.clone();
    let agent = Function::new(
        ctx.clone(),
        Async(move |input_json: String| {
            let host = active(&slot).map(|host| host.snapshot());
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
    host.cancel.is_cancelled()
        || host
            .deadline
            .get()
            .is_some_and(|deadline| Instant::now() >= deadline)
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
    let started = Instant::now();
    let out = (host.call_agent)(&input).await;
    // Waiting on the child does not consume the script's own budget.
    if let Some(deadline) = host.deadline.get() {
        host.deadline.set(Some(deadline + started.elapsed()));
    }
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
        success_envelope(&out)
    }
}

/// Exact message tools::execute("agent") returns for a direct call.
pub(super) const AGENT_DIRECT_ERROR: &str = "the agent tool runs through the turn loop (it spawns a child session); it cannot run as a direct tool call";
