//! Sandbox construction and the per-thread warm pool (OIR-80): building a
//! QuickJS runtime/context and evaluating the prelude is a large transient
//! allocation. The daemon pre-builds one pristine sandbox during startup
//! warm-up and keeps it ready; the next `execute` takes it (a sandbox is
//! never reused between scripts) so that cost lands in the daemon baseline
//! instead of the first user codemode call. Calls without a warm sandbox
//! (or concurrent ones) build a fresh one exactly as before.

use std::cell::RefCell;

use rquickjs::{AsyncContext, AsyncRuntime, CatchResultExt, Ctx, Value};

use super::bridge::{self, RunSlot};
use super::support::{PRELUDE, all_tools_json, caught_message};

/// One fresh sandbox: runtime, context with the prelude evaluated, and the
/// slot its host bridges read the active run from.
pub(super) struct Sandbox {
    pub(super) rt: AsyncRuntime,
    pub(super) ctx: AsyncContext,
    pub(super) slot: RunSlot,
}

thread_local! {
    static WARM: RefCell<Option<Sandbox>> = const { RefCell::new(None) };
}

/// Build a fresh sandbox: runtime, context, host bridges and the prelude.
pub(super) async fn build() -> Result<Sandbox, String> {
    let rt = AsyncRuntime::new().map_err(|e| format!("error: runtime: {e}"))?;
    let ctx = AsyncContext::full(&rt)
        .await
        .map_err(|e| format!("error: context: {e}"))?;
    let slot = bridge::new_slot();
    let built = ctx
        .async_with(async |ctx: Ctx<'_>| {
            bridge::register_all(&ctx, &slot).map_err(|msg| format!("error: {msg}"))?;
            let prelude = PRELUDE.replace("__TOOLS_JSON__", &all_tools_json());
            ctx.eval::<Value, _>(prelude.as_str())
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

/// Pre-build one pristine sandbox for this thread's next `execute`.
pub(crate) async fn warm() -> Result<(), String> {
    if WARM.with(|pool| pool.borrow().is_some()) {
        return Ok(());
    }
    let sandbox = build().await?;
    WARM.with(|pool| {
        *pool.borrow_mut() = Some(sandbox);
    });
    Ok(())
}

/// Take the pre-warmed sandbox, if any (consumed once, never shared).
pub(super) fn take_warm() -> Option<Sandbox> {
    WARM.with(|pool| pool.borrow_mut().take())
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
