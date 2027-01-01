use super::turn_subagent::{PreparedAgent, PreparedOutcome};
use super::*;

/// Run one prepared child turn with caller-chosen prompt (executor's runner loop: first round per fresh/fork/resumed, wake rounds None;
/// fork loops on the seeded session). Child text is suppressed.
/// First-round prompt for a prepared child: fork-fresh children
/// already carry the parent history (None); every other first
/// round appends its task. Wake rounds always pass None.
pub(super) fn first_prompt(prep: &PreparedAgent) -> Option<&str> {
    if !prep.plan.resumed && prep.plan.request.context == subagent::Context::Fork {
        None
    } else {
        Some(prep.plan.request.task.as_str())
    }
}

pub(super) async fn run_prepared_child(
    store: &mut Store,
    prep: &PreparedAgent,
    opts: &StreamOptions,
    prompt: Option<&str>,
    cancel: &CancellationToken,
    on_event: &mut dyn FnMut(TurnEvent),
    timed_out: &std::sync::atomic::AtomicBool,
) -> PreparedOutcome {
    let child_cancel = cancel.child_token();
    let mut child_opts = opts.clone();
    if let Some(effort) = &prep.plan.template.effort {
        child_opts.effort = effort.clone();
    }
    if let Some(resolved) = &prep.plan.resolved {
        child_opts.spec = Some(resolved.spec.clone());
    }
    let run = TurnRun::new(
        &prep.plan.job_id,
        prompt,
        &prep.params,
        &prep.tool_ctx,
        &child_opts,
        &child_cancel,
    );
    let result = run_child_boxed(
        store,
        &run,
        &mut |_t: &str| {},
        on_event,
        prep.setup.clone(),
    )
    .await;
    if child_cancel.is_cancelled()
        && let Err(e) = &result
    {
        let _ = e;
        let __c1 = store.head_path(&prep.plan.job_id);
        let report = __c1.map_or_default(|evs| subagent::last_report(&evs, &prep.plan.job_id));
        let report_path = subagent::write_report(&report).unwrap_or_default();
        let timed_out = timed_out.load(std::sync::atomic::Ordering::SeqCst);
        let content = if !report.is_empty() {
            report
        } else if timed_out {
            "timeout: subagent job timed out".to_owned()
        } else {
            "cancelled: subagent job was killed".to_owned()
        };
        return PreparedOutcome {
            content,
            status: if timed_out {
                "timeout".to_owned()
            } else {
                "cancelled".to_owned()
            },
            usage: Usage::default(),
            report_path,
        };
    }
    match result {
        Ok(outcome) => {
            let report = store
                .head_path(&prep.plan.job_id)
                .map_or_default(|evs| subagent::last_report(&evs, &prep.plan.job_id));
            let report_path = subagent::write_report(&report).unwrap_or_default();
            PreparedOutcome {
                content: if report.is_empty() {
                    "(the subagent job produced no report)".to_owned()
                } else {
                    report
                },
                status: outcome.stop_reason.unwrap_or_else(|| "stop".to_owned()),
                usage: outcome.usage,
                report_path,
            }
        }
        Err(e) => PreparedOutcome {
            content: format!("subagent job failed: {e}"),
            status: "error".to_owned(),
            usage: Usage::default(),
            report_path: String::new(),
        },
    }
}
