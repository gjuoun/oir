use super::*;
pub(crate) fn executor_setup(
    fx: &Fixture,
    base: &str,
    session_run: Option<SessionRunFactory>,
) -> (TurnSetup, TurnParams, ToolCtx, StreamOptions) {
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let mut p = params();
    p.session_run = session_run;
    (setup, p, tool_ctx(&fx.dir), opts_for(base))
}
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prep_and_submit(
    fx: &mut Fixture,
    call_id: &str,
    input: &serde_json::Value,
    tctx: &ToolCtx,
    tp: &TurnParams,
    cancel: &CancellationToken,
    setup: &TurnSetup,
    opts: &StreamOptions,
) -> Result<(String, bool), String> {
    let __a0 = &mut fx.store;
    let prep = prep_agent(__a0, &fx.sid, call_id, input, tctx, tp, cancel, setup).await?;
    Ok(submit_prep(fx.store.clone(), &fx.sid, prep, opts, cancel).await)
}
pub(crate) async fn prep_and_submit_default(
    fx: &mut Fixture,
    call_id: &str,
    input: &serde_json::Value,
    cancel: &CancellationToken,
    opts: &StreamOptions,
) -> Result<(String, bool), String> {
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, &fx.dir);
    setup.set_templates(test_templates(), false);
    let tctx = tool_ctx(&fx.dir);
    let p = params();
    prep_and_submit(fx, call_id, input, &tctx, &p, cancel, &setup, opts).await
}
pub(crate) async fn prep_fx(
    fx: &mut Fixture,
    call_id: &str,
    input: &serde_json::Value,
    tctx: &ToolCtx,
    p: &TurnParams,
    cancel: &CancellationToken,
    setup: &TurnSetup,
) -> Result<crate::kernel::turn::turn_subagent::PreparedAgent, String> {
    prep_agent(
        &mut fx.store,
        &fx.sid,
        call_id,
        input,
        tctx,
        p,
        cancel,
        setup,
    )
    .await
}
