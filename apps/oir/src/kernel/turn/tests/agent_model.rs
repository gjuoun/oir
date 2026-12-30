use super::agent_support::*;
use super::*;
use crate::kernel::catalog::{ModelResolver, ResolvedModel};
use crate::kernel::turn::turn_subagent::{first_prompt, prepare_agent_call, run_prepared_child};

fn model_template(name: &str, model: Option<&str>) -> subagent::Template {
    subagent::Template {
        name: name.to_owned(),
        description: "model test".to_owned(),
        model: model.map(ToOwned::to_owned),
        effort: None,
        context: subagent::Context::Fresh,
        tools: None,
        prompt: "MODEL TEST BODY".to_owned(),
    }
}

/// Fake resolver: `group/pro` resolves to a spec on the mock server
/// (so the child wire request stays observable), anything else errors.
fn fake_resolver(base: String) -> ModelResolver {
    Arc::new(move |id: &str| {
        if id == "group/pro" {
            Ok(ResolvedModel {
                spec: ModelSpec {
                    id: "group/pro".to_owned(),
                    wire: WireApi::Completions,
                    base_url: base.clone(),
                    credential: Credential::ApiKey("acme".to_owned()),
                    caps: ModelCaps::default(),
                },
                max_tokens: 2048,
                context_window: 64000,
            })
        } else {
            Err(format!("unknown model: {id}"))
        }
    })
}

fn setup_with(template: subagent::Template, dir: &Path) -> TurnSetup {
    let mut setup = TurnSetup::root(Limits::default(), Subagents::On, None, None, dir);
    setup.set_templates(Arc::new(vec![template]), true);
    setup
}

#[tokio::test]
async fn agent_model_template_overrides_child_spec() {
    let mut fx = fixture("agent-model-override");
    let responses = Arc::new(vec![sse_resp(&text_sse("PRO REPORT"))]);
    let (base, bodies, server) = start_mock({
        let responses = responses.clone();
        move |n| {
            let idx = (n - 1).min(responses.len() - 1);
            responses[idx].clone()
        }
    });
    let setup = setup_with(model_template("pro-worker", Some("group/pro")), &fx.dir);
    let mut p = params();
    p.model_resolver = Some(fake_resolver(base.clone()));
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();
    let opts = opts_for(base);
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_1",
        subagent::PROMPT_NAME,
        &json!({"preset": "pro-worker", "task": "do pro thing"}),
        &tctx,
        &p,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare pro child");
    assert_eq!(prep.params.model, "group/pro");
    assert_eq!(prep.params.max_tokens, 2048, "caps-derived max_tokens");
    assert_eq!(
        prep.params.context_window, 64000,
        "caps-derived context_window"
    );
    let mut no_events = |_e: TurnEvent| {};
    let out = run_prepared_child(
        &mut fx.store,
        &prep,
        &opts,
        first_prompt(&prep),
        &cancel,
        &mut no_events,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .await;
    assert_eq!(out.content, "PRO REPORT");
    server.abort();
    let bodies = bodies.lock().expect("bodies");
    assert_eq!(bodies.len(), 1, "only the child request hits the mock");
    assert!(
        bodies[0].contains("\"group/pro\""),
        "child wire request uses the template model: {}",
        &bodies[0][..400.min(bodies[0].len())]
    );
}

#[tokio::test]
async fn agent_model_absent_keeps_parent_spec() {
    let mut fx = fixture("agent-model-absent");
    let responses = Arc::new(vec![sse_resp(&text_sse("PLAIN REPORT"))]);
    let (base, bodies, server) = start_mock({
        let responses = responses.clone();
        move |n| {
            let idx = (n - 1).min(responses.len() - 1);
            responses[idx].clone()
        }
    });
    let setup = setup_with(model_template("plain-worker", None), &fx.dir);
    let mut p = params();
    // A resolver that rejects everything must never be consulted.
    p.model_resolver = Some(Arc::new(|id: &str| Err(format!("unknown model: {id}"))));
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();
    let opts = opts_for(base);
    let prep = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_1",
        subagent::PROMPT_NAME,
        &json!({"preset": "plain-worker", "task": "do plain thing"}),
        &tctx,
        &p,
        &cancel,
        &setup,
    )
    .await
    .expect("prepare plain child");
    assert_eq!(prep.params.model, "group/flash");
    assert_eq!(prep.params.max_tokens, 1024, "parent max_tokens kept");
    let mut no_events = |_e: TurnEvent| {};
    let out = run_prepared_child(
        &mut fx.store,
        &prep,
        &opts,
        first_prompt(&prep),
        &cancel,
        &mut no_events,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .await;
    assert_eq!(out.content, "PLAIN REPORT");
    server.abort();
    let bodies = bodies.lock().expect("bodies");
    assert_eq!(bodies.len(), 1, "only the child request hits the mock");
    assert!(
        bodies[0].contains("\"group/flash\""),
        "child wire request keeps the parent model: {}",
        &bodies[0][..400.min(bodies[0].len())]
    );
}

#[tokio::test]
async fn agent_model_unknown_is_explicit_error_no_orphan() {
    let mut fx = fixture("agent-model-unknown");
    let setup = setup_with(model_template("bad-worker", Some("group/nope")), &fx.dir);
    let mut p = params();
    p.model_resolver = Some(Arc::new(|id: &str| {
        Err(format!(
            "unknown model: {id} (configured models: group/flash)"
        ))
    }));
    let tctx = tool_ctx(&fx.dir);
    let cancel = CancellationToken::new();
    let err = prepare_agent_call(
        &mut fx.store,
        &fx.sid,
        "call_1",
        subagent::PROMPT_NAME,
        &json!({"preset": "bad-worker", "task": "doomed thing"}),
        &tctx,
        &p,
        &cancel,
        &setup,
    )
    .await;
    let Err(err) = err else {
        panic!("unresolvable template model must fail at spawn");
    };
    assert!(err.contains("group/nope"), "error names the model: {err}");
    assert!(
        err.contains("bad-worker"),
        "error names the template: {err}"
    );
    assert!(
        child_sessions(&fx.store, &fx.sid).is_empty(),
        "no orphan child session left behind"
    );
}
