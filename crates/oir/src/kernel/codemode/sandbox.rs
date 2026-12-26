//! Sandbox construction and the per-thread warm pool (OIR-80 / OIR-98):
//! building a QuickJS runtime/context and evaluating the prelude is a large
//! transient allocation. The pool can hold up to `WARM_POOL` pristine
//! sandboxes; each `execute` takes one (a sandbox is never reused between
//! scripts). Drained runtimes go back to a separate pool (`release_runtime`)
//! so the next execute reuses the runtime (atom table, heap pages) with a
//! fresh context. Since SZ-3 the daemon does not pre-fill the pool at startup
//! (retaining QuickJS contexts cost idle RSS); `execute` builds a fresh
//! sandbox when the pool is empty, as it always did for concurrent calls.

use std::cell::RefCell;

use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Ctx, Value};

use super::bridge::{self, RunSlot};
use super::support::{PRELUDE, caught_message};

/// One fresh sandbox: runtime, context with the prelude evaluated, and the
/// slot its host bridges read the active run from.
pub(super) struct Sandbox {
    pub(super) rt: AsyncRuntime,
    pub(super) ctx: AsyncContext,
    pub(super) slot: RunSlot,
}

/// Capacity of the per-thread warm sandbox pool (OIR-98).
pub(crate) const WARM_POOL: usize = 2;

thread_local! {
    static WARM: RefCell<Vec<Sandbox>> = const { RefCell::new(Vec::new()) };
    static RT_POOL: RefCell<Vec<AsyncRuntime>> = const { RefCell::new(Vec::new()) };
}

/// Take a pooled runtime (its atom table and heap pages survive) or build
/// a fresh one. A pooled runtime carries no per-run state: `release_runtime`
/// clears the interrupt handler and memory limit the previous script set,
/// because the next build evals the trusted prelude before `execute`
/// installs its own limit.
fn take_runtime() -> Result<AsyncRuntime, String> {
    let pooled = RT_POOL.with(|pool| pool.borrow_mut().pop());
    match pooled {
        Some(rt) => Ok(rt),
        None => AsyncRuntime::new().map_err(|e| format!("error: runtime: {e}")),
    }
}

/// Return a drained runtime to the pool (bounded like the warm pool);
/// excess runtimes are dropped.
pub(super) async fn release_runtime(rt: AsyncRuntime) {
    rt.set_memory_limit(0).await;
    rt.set_interrupt_handler(None).await;
    let room = RT_POOL.with(|pool| pool.borrow().len() < WARM_POOL);
    if room {
        RT_POOL.with(|pool| pool.borrow_mut().push(rt));
    }
}

/// Build a fresh sandbox: runtime, context, host bridges and the prelude.
pub(super) async fn build() -> Result<Sandbox, String> {
    let rt = take_runtime()?;
    let ctx = AsyncContext::full(&rt)
        .await
        .map_err(|e| format!("error: context: {e}"))?;
    let slot = bridge::new_slot();
    let built = ctx
        .async_with(async |ctx: Ctx<'_>| {
            bridge::register_all(&ctx, &slot).map_err(|msg| format!("error: {msg}"))?;
            ctx.eval::<Value, _>(PRELUDE)
                .catch(&ctx)
                .map_err(caught_message)
                .map_err(|e| format!("error: prelude: {e}"))?;
            Ok::<(), String>(())
        })
        .await;
    match built {
        Ok(Ok(())) => Ok(Sandbox { rt, ctx, slot }),
        Ok(Err(msg)) => Err(msg),
        Err(job) => Err(format!("error: {}", job_message(&ctx, &job).await)),
    }
}

/// Fill this thread's warm pool to `WARM_POOL` pristine sandboxes.
/// Retained for tests; the daemon no longer pre-warms at startup (SZ-3),
/// so `execute` builds a fresh sandbox when the pool is empty.
#[allow(dead_code)]
pub(crate) async fn warm() -> Result<(), String> {
    loop {
        let have = WARM.with(|pool| pool.borrow().len());
        if have >= WARM_POOL {
            return Ok(());
        }
        let sandbox = build().await?;
        WARM.with(|pool| pool.borrow_mut().push(sandbox));
    }
}

/// Take one pre-warmed sandbox, if any (consumed once, never shared).
pub(super) fn take_warm() -> Option<Sandbox> {
    WARM.with(|pool| pool.borrow_mut().pop())
}

/// Message of an uncaught job rejection: `name: message`, `Error: message`
/// or empty when the value carries none.
pub(super) async fn job_message(ctx: &AsyncContext, job: &rquickjs::JobError) -> String {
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
