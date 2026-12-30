use super::*;

/// OIR-179 kernel-test helper: wait for live notify agent jobs of
/// the fixture session to settle, then run one "continue" turn
/// whose first step boundary injects their reports. Runner-less
/// kernel tests inject explicitly this way (plan Step 3); the
/// daemon/subagent runners do it automatically in production.
#[allow(clippy::too_many_arguments)]
pub(super) async fn continue_after_settle(
    fx: &mut Fixture,
    base: String,
    cancel: &CancellationToken,
    limits: Limits,
    turn_params: &TurnParams,
    templates: Arc<Vec<subagent::Template>>,
    mcp: Option<Arc<Supervisor>>,
) {
    for _ in 0..500 {
        if !crate::kernel::jobs::has_live_notify(&fx.sid, crate::kernel::jobs::JobKind::Agent) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let _ = tokio::time::timeout(
        Duration::from_secs(15),
        run_turn_with_events_mcp(
            &mut fx.store,
            &fx.sid,
            "continue",
            turn_params,
            &tool_ctx(&fx.dir),
            &opts_for(base),
            cancel,
            limits,
            Subagents::On,
            mcp,
            templates,
            Arc::new(Vec::new()),
            Arc::new(Vec::new()),
            4,
            &mut |_t: &str| {},
            &mut |_e: TurnEvent| {},
        ),
    )
    .await;
}

pub(super) async fn run_routed_seq_continue(
    tag: &str,
    parent_prompt: &str,
    parent_responses: Vec<Vec<u8>>,
    child_responses: Vec<Vec<u8>>,
    limits: Limits,
) -> (Fixture, Arc<Mutex<Vec<String>>>, TurnOutcome) {
    super::agent_support::run_routed_seq_full_impl(
        tag,
        parent_prompt,
        parent_responses,
        child_responses,
        limits,
        &params(),
        super::agent_support::test_templates(),
        None,
        true,
    )
    .await
}
