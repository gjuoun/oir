//! Turn-independent subagent job service for host-mode sessions (OIR-158).
//!
//! Host mode (an external harness as the main agent) has no oir turn
//! loop, so the `agent_*` tools cannot ride the loop's pending queue.
//! This service owns the same root-level setup (templates, limits, child
//! registry) and runs each spawned job on its own worker thread with a
//! current-thread runtime; the report lands on the parent session as an
//! `agent_report` event, exactly like a loop-drained job.

use std::sync::Arc;

use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use super::agent_control::{kill_agent, prompt_active_error, steer_agent};
use super::agent_host::background_ack;
use super::turn_subagent::{
    PreparedAgent, PreparedOutcome, run_prepared_child, spawn_agent, validate_agent_call,
};
use super::*;

/// One host session's subagent job service.
#[derive(Clone)]
pub struct HostAgentService {
    store: Store,
    parent_sid: String,
    params: TurnParams,
    tool_ctx: ToolCtx,
    setup: TurnSetup,
    opts: StreamOptions,
    cancel: CancellationToken,
}

impl HostAgentService {
    /// Builds the service for one host session from its root-level pieces.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        store: Store,
        parent_sid: String,
        params: TurnParams,
        tool_ctx: ToolCtx,
        opts: StreamOptions,
        limits: Limits,
        subagents: Subagents,
        mcp: Option<Arc<Supervisor>>,
        templates: Arc<Vec<subagent::Template>>,
        peer_templates: Arc<Vec<crate::kernel::peer::PeerTemplate>>,
        peer_errors: Arc<Vec<crate::kernel::peer::PeerLoadError>>,
        peer_max_parallel: u32,
    ) -> Self {
        let mut setup = TurnSetup::root_with(
            limits,
            subagents,
            params.system_prompt.as_ref(),
            params.append_system_prompt.as_ref(),
            &tool_ctx.cwd,
            params.system_prebuilt.as_ref(),
            params.layerfs_section.as_ref(),
        );
        setup.oir_host = params.oir_host.clone();
        setup.mcp = mcp;
        setup.set_templates(templates, true);
        setup.set_peers(peer_templates, peer_errors, peer_max_parallel, true);
        Self {
            store,
            parent_sid,
            params,
            tool_ctx,
            setup,
            opts,
            cancel: CancellationToken::new(),
        }
    }

    /// True while at least one job of this service is running.
    #[must_use]
    pub fn has_running(&self) -> bool {
        self.setup
            .running
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .next()
            .is_some()
    }

    /// Runs one `agent_prompt` / `agent_steer` / `agent_kill` call: returns
    /// the ack text, or the error message.
    pub async fn call(&self, tool: &str, input: &Value) -> Result<String, String> {
        validate_agent_call("", tool, input, &self.setup)?;
        let req = subagent::parse_agent_request_for(tool, input, &self.setup.templates)
            .map_err(|e| e.to_string())?;
        match req.action {
            subagent::AgentAction::Kill => {
                let mut store = self.store.clone();
                let target = req.job_id.as_deref().unwrap_or_default();
                kill_agent(
                    &mut store,
                    &self.setup,
                    &self.parent_sid,
                    &mut Vec::new(),
                    target,
                )
            }
            subagent::AgentAction::Steer => {
                let mut store = self.store.clone();
                let target = req.job_id.as_deref().unwrap_or_default();
                steer_agent(
                    &mut store,
                    &self.setup,
                    &self.parent_sid,
                    &[],
                    target,
                    &req.task,
                )
            }
            subagent::AgentAction::Prompt => {
                if let Some(target) = req.job_id.as_deref()
                    && let Some(msg) = prompt_active_error(&self.setup, &[], target)
                {
                    return Err(msg);
                }
                let mut store = self.store.clone();
                let prep = spawn_agent(
                    &mut store,
                    &self.parent_sid,
                    "",
                    tool,
                    input,
                    &self.tool_ctx,
                    &self.params,
                    &self.setup,
                    true,
                )
                .await?;
                let ack = background_ack(&prep.plan);
                self.run_job(prep);
                Ok(ack)
            }
        }
    }

    /// Runs one prepared job on its own worker thread (turn state is not
    /// Send) and appends its report to the parent session when done.
    fn run_job(&self, prep: PreparedAgent) {
        let mut store = self.store.clone();
        let parent_sid = self.parent_sid.clone();
        let opts = self.opts.clone();
        let cancel = self.cancel.clone();
        let job = JobMeta::of(&prep);
        let thread_job = job.clone();
        let spawned = std::thread::Builder::new()
            .name("oir-host-agent".to_owned())
            .spawn(move || {
                let outcome = run_on_thread(&mut store, &prep, &opts, &cancel);
                append_report(&mut store, &parent_sid, &thread_job, &outcome);
            });
        if spawned.is_err() {
            let outcome = PreparedOutcome {
                content: "subagent job failed: could not start the worker thread".to_owned(),
                status: "error".to_owned(),
                usage: Usage::default(),
                report_path: String::new(),
            };
            append_report(&mut self.store.clone(), &self.parent_sid, &job, &outcome);
        }
    }
}

/// Runs one child turn on a fresh current-thread runtime.
fn run_on_thread(
    store: &mut Store,
    prep: &PreparedAgent,
    opts: &StreamOptions,
    cancel: &CancellationToken,
) -> PreparedOutcome {
    let runtime = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(e) => {
            return PreparedOutcome {
                content: format!("subagent job failed: runtime: {e}"),
                status: "error".to_owned(),
                usage: Usage::default(),
                report_path: String::new(),
            };
        }
    };
    runtime.block_on(async {
        let mut noop = |_event: TurnEvent| {};
        run_prepared_child(store, prep, opts, cancel, &mut noop).await
    })
}

/// Job identity needed to write the report after `prep` moved to its thread.
#[derive(Clone)]
struct JobMeta {
    job_id: String,
    preset: String,
    description: String,
}

impl JobMeta {
    fn of(prep: &PreparedAgent) -> Self {
        Self {
            job_id: prep.plan.job_id.clone(),
            preset: prep.plan.template.name.clone(),
            description: prep.plan.template.description.clone(),
        }
    }
}

/// Appends the job's `agent_report` event to the parent session.
fn append_report(store: &mut Store, parent_sid: &str, job: &JobMeta, outcome: &PreparedOutcome) {
    let payload = subagent::report_payload(
        &job.job_id,
        &job.preset,
        &job.description,
        &outcome.status,
        &outcome.content,
        "",
        &outcome.report_path,
        &json!({
            "input_tokens": outcome.usage.input_tokens,
            "output_tokens": outcome.usage.output_tokens,
            "cache_read_tokens": outcome.usage.cache_read_tokens,
            "cache_write_tokens": outcome.usage.cache_write_tokens,
        }),
    );
    let _ = store.append(
        parent_sid,
        subagent::KIND_REPORT,
        &payload,
        AppendOptions {
            tainted: true,
            ..Default::default()
        },
    );
}
