//! Host for codemode inner `tools.agent_prompt`/`agent_steer`/`agent_kill`
//! calls (OIR-76). One `AgentHost`
//! is shared (via `Rc`) across every inner agent call of one outer
//! codemode call. All fields are owned clones (`Store` is a cheap Arc
//! handle), so the async hook future is `'static` and job turns run
//! while the parent turn awaits the script. Inner calls are detached:
//! the job session is real and no `agent_spawn` or inner `tool_result`
//! event is written to the parent; only the outer codemode `tool_result`
//! lands there, and the drained job's `agent_report` still lands on the
//! parent at the next step boundary.

use std::cell::RefCell;
use std::rc::Rc;

use super::agent_control::{kill_agent, prompt_active_error, steer_agent};
use super::agent_slots::AgentSlots;
use super::turn_subagent::{PreparedAgent, spawn_agent, validate_agent_call};
use super::*;
use crate::kernel::codemode::{AgentFuture, AgentHook};

/// Ack text returned immediately for an agent_prompt call (jobs always
/// run in the background)
/// (shared by the direct agent branch and codemode inner agent calls).
pub(super) fn background_ack(plan: &subagent::SpawnPlan) -> String {
    format!(
        "Started background subagent job {} (preset {}); steer it while running or queued with agent_steer, cancel its current turn with agent_kill, or continue it once finished with agent_prompt. Its report will arrive as a message when it finishes; continue with other work meanwhile.",
        plan.job_id, plan.template.name
    )
}

pub(super) struct AgentHost {
    store: Store,
    parent_sid: String,
    call_id: String,
    params: TurnParams,
    tool_ctx: ToolCtx,
    setup: TurnSetup,
    cancel: CancellationToken,
    slots: AgentSlots,
    /// Prepared background jobs collected during one codemode call;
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
            cancel: cancel.clone(),
            slots: slots.clone(),
            background: RefCell::new(Vec::new()),
        })
    }

    /// Background jobs queued by `tools.agent_prompt` calls
    /// during this codemode call; moved into the parent turn's queue.
    pub(super) fn take_background(&self) -> Vec<PreparedAgent> {
        std::mem::take(&mut *self.background.borrow_mut())
    }

    /// Async agent-tool hook passed to `codemode::execute`.
    pub(super) fn hook(self: &Rc<Self>) -> AgentHook {
        let host = self.clone();
        Rc::new(move |name: &str, input: &Value| host.clone().call(name.to_owned(), input.clone()))
    }

    fn call(self: Rc<Self>, tool_name: String, input: Value) -> AgentFuture {
        Box::pin(async move { self.run(&tool_name, input).await })
    }

    async fn run(&self, tool_name: &str, input: Value) -> ToolOutput {
        if self.cancel.is_cancelled() {
            return ToolOutput::err("cancelled");
        }
        if let Some(sid) = self.tool_ctx.session.as_deref() {
            crate::tools::shell::record_tool_call(sid, false);
        }
        if let Err(msg) = validate_agent_call(&self.call_id, tool_name, &input, &self.setup) {
            return ToolOutput::err(msg);
        }
        // Steer and kill never allocate a session or a slot; a prompt
        // whose job is finished falls through to the continue path
        // below, while a prompt on a running/queued job is an error.
        match subagent::parse_agent_request_for(tool_name, &input, &self.setup.templates) {
            Ok(req) if req.action == subagent::AgentAction::Kill => {
                let mut store = self.store.clone();
                let mut pending = self.background.borrow_mut();
                let target = req.job_id.as_deref().unwrap_or_default();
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
            Ok(req) if req.action == subagent::AgentAction::Steer => {
                let mut store = self.store.clone();
                let pending = self.background.borrow();
                let target = req.job_id.as_deref().unwrap_or_default();
                return match steer_agent(
                    &mut store,
                    &self.setup,
                    &self.parent_sid,
                    &pending,
                    target,
                    &req.task,
                ) {
                    Ok(msg) => ToolOutput::ok(msg),
                    Err(msg) => ToolOutput::err(msg),
                };
            }
            Ok(req) if req.job_id.is_some() => {
                let target = req.job_id.as_deref().unwrap_or_default();
                let active_error = {
                    let pending = self.background.borrow();
                    prompt_active_error(&self.setup, &pending, target)
                };
                if let Some(msg) = active_error {
                    return ToolOutput::err(msg);
                }
            }
            Ok(_) => {}
            Err(e) => return ToolOutput::err(e.to_string()),
        }
        // Only calls holding a slot allocate a job session; the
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
            tool_name,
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
        // Jobs always run in the background: queue the prepared job for
        // the parent turn's step-boundary drain and ack at once.
        let ack = background_ack(&prep.plan);
        self.background.borrow_mut().push(prep);
        ToolOutput::ok(ack)
    }
}
