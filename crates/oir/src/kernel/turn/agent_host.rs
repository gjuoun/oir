//! Host for codemode inner `tools.agent` calls (OIR-76). One `AgentHost`
//! is shared (via `Rc`) across every inner agent call of one outer
//! codemode call. All fields are owned clones (`Store` is a cheap Arc
//! handle), so the async hook future is `'static` and child turns run
//! while the parent turn awaits the script. Inner calls are detached:
//! the child session is real but no `agent_spawn` / `agent_report` /
//! inner `tool_result` event is written to the parent; only the outer
//! codemode `tool_result` lands there.

use std::cell::RefCell;
use std::rc::Rc;

use super::agent_control::{kill_agent, steer_if_active};
use super::agent_slots::AgentSlots;
use super::turn_subagent::{PreparedAgent, run_prepared_child, spawn_agent, validate_agent_call};
use super::*;
use crate::kernel::codemode::{AgentFuture, AgentHook};

/// Ack text returned immediately for a `background: true` agent call
/// (shared by the direct agent branch and codemode inner agent calls).
pub(super) fn background_ack(plan: &subagent::SpawnPlan) -> String {
    format!(
        "Started background agent {} ({} \u{00b7} {}). Its report will arrive as a message when it finishes; continue with other work meanwhile. Prompt it with child {} (steers while running/queued, continues when finished); kill it with child {}.",
        plan.child_id, plan.template.name, plan.request.description, plan.child_id, plan.child_id
    )
}

pub(super) struct AgentHost {
    store: Store,
    parent_sid: String,
    call_id: String,
    params: TurnParams,
    tool_ctx: ToolCtx,
    setup: TurnSetup,
    opts: StreamOptions,
    cancel: CancellationToken,
    slots: AgentSlots,
    /// Prepared background children collected during one codemode call;
    /// the turn loop drains them at the next step boundary.
    background: RefCell<Vec<PreparedAgent>>,
}

impl AgentHost {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        store: &Store,
        parent_sid: &str,
        call_id: &str,
        params: &TurnParams,
        tool_ctx: &ToolCtx,
        setup: &TurnSetup,
        opts: &StreamOptions,
        cancel: &CancellationToken,
        slots: &AgentSlots,
    ) -> Rc<Self> {
        Rc::new(Self {
            store: store.clone(),
            parent_sid: parent_sid.to_owned(),
            call_id: call_id.to_owned(),
            params: params.clone(),
            tool_ctx: tool_ctx.clone(),
            setup: setup.clone(),
            opts: opts.clone(),
            cancel: cancel.clone(),
            slots: slots.clone(),
            background: RefCell::new(Vec::new()),
        })
    }

    /// Background children queued by `tools.agent({ background: true })`
    /// during this codemode call; moved into the parent turn's queue.
    pub(super) fn take_background(&self) -> Vec<PreparedAgent> {
        std::mem::take(&mut *self.background.borrow_mut())
    }

    /// Async `tools.agent(input)` hook passed to `codemode::execute`.
    pub(super) fn hook(self: &Rc<Self>) -> AgentHook {
        let host = self.clone();
        Rc::new(move |input: &Value| host.clone().call(input.clone()))
    }

    fn call(self: Rc<Self>, input: Value) -> AgentFuture {
        Box::pin(async move { self.run(input).await })
    }

    async fn run(&self, input: Value) -> ToolOutput {
        if self.cancel.is_cancelled() {
            return ToolOutput::err("cancelled");
        }
        if let Some(sid) = self.tool_ctx.session.as_deref() {
            crate::tools::shell::record_tool_call(sid, false);
        }
        if let Err(msg) = validate_agent_call(&self.call_id, &input, &self.setup) {
            return ToolOutput::err(msg);
        }
        // Kill and prompt-with-child steering never allocate a session
        // or a slot; a prompt whose child is not active falls through
        // to the continue path below.
        match subagent::parse_agent_request(&input, &self.setup.templates) {
            Ok(req) if req.action == subagent::AgentAction::Kill => {
                let mut store = self.store.clone();
                let mut pending = self.background.borrow_mut();
                let target = req.child.as_deref().unwrap_or_default();
                return match kill_agent(
                    &mut store,
                    &self.setup,
                    &self.parent_sid,
                    &mut pending,
                    target,
                ) {
                    Ok(msg) => ToolOutput::ok(msg),
                    Err(msg) => ToolOutput::err(msg),
                };
            }
            Ok(req) if req.child.is_some() => {
                let steered = {
                    let mut store = self.store.clone();
                    let pending = self.background.borrow();
                    let target = req.child.as_deref().unwrap_or_default();
                    steer_if_active(&mut store, &self.setup, &pending, target, &req.task)
                };
                match steered {
                    Ok(Some(msg)) => return ToolOutput::ok(msg),
                    Ok(None) => {}
                    Err(msg) => return ToolOutput::err(msg),
                }
            }
            Ok(_) => {}
            Err(e) => return ToolOutput::err(e.to_string()),
        }
        // Only calls holding a slot allocate a child session; the
        // permit is dropped (released) on every return path below.
        let Some(_permit) = self.slots.acquire(&self.cancel).await else {
            return ToolOutput::err("cancelled");
        };
        if self.cancel.is_cancelled() {
            return ToolOutput::err("cancelled");
        }
        let mut store = self.store.clone();
        let prep = match spawn_agent(
            &mut store,
            &self.parent_sid,
            &self.call_id,
            &input,
            &self.tool_ctx,
            &self.params,
            &self.setup,
            true,
        )
        .await
        {
            Ok(p) => p,
            Err(msg) => return ToolOutput::err(msg),
        };
        if prep.plan.request.background {
            let ack = background_ack(&prep.plan);
            self.background.borrow_mut().push(prep);
            return ToolOutput::ok(ack);
        }
        self.run_child(&mut store, &prep).await
    }

    async fn run_child(&self, store: &mut Store, prep: &PreparedAgent) -> ToolOutput {
        let mut no_events = |_ev: TurnEvent| {};
        let out = run_prepared_child(store, prep, &self.opts, &self.cancel, &mut no_events).await;
        ToolOutput {
            content: out.content,
            is_error: out.is_error,
            change: None,
            images: Vec::new(),
        }
    }
}
