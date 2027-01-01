use super::*;
use crate::kernel::catalog::{ModelResolver, ResolvedModel};
use crate::kernel::mcp::tests::fixtures::model_spec;
use crate::kernel::turn::turn_subagent::prepare_agent_call;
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
fn fake_resolver(base: String) -> ModelResolver {
    Arc::new(move |id: &str| {
        if id == "group/pro" {
            Ok(ResolvedModel {
                spec: model_spec("group/pro", WireApi::Completions, &base, "acme"),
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
async fn agent_model_template_overrides_or_keeps_parent_spec() {
    for (tag, tpl, tpl_model, expect_model, expect_max, expect_cw, report, wire) in [
        (
            "agent-model-override",
            "pro-worker",
            Some("group/pro"),
            "group/pro",
            2048,
            Some(64000),
            "PRO REPORT",
            "\"group/pro\"",
        ),
        (
            "agent-model-absent",
            "plain-worker",
            None,
            "group/flash",
            1024,
            None,
            "PLAIN REPORT",
            "\"group/flash\"",
        ),
    ] {
        set_case(tag);
        let mut fx = fixture(tag);
        let (base, bodies, server) = fixed_mock(tr(report));
        let setup = setup_with(model_template(tpl, tpl_model), &fx.dir);
        let mut p = params();
        p.model_resolver = Some(fake_resolver(base.clone()));
        let tctx = tool_ctx(&fx.dir);
        let cancel = CancellationToken::new();
        let opts = opts_for(&base);
        let input = json!({"preset": tpl, "task": "do thing"});
        let __g0 = prep_fx(&mut fx, "call_1", &input, &tctx, &p, &cancel, &setup).await;
        let prep = __g0.expect("prepare child");
        assert_eq!(prep.params.model, expect_model, "{tag}");
        assert_eq!(prep.params.max_tokens, expect_max, "{tag}");
        if let Some(cw) = expect_cw {
            assert_eq!(prep.params.context_window, cw, "{tag}");
        }
        let __a = &run_prep_child(&mut fx, &prep, &opts, &cancel).await;
        let __b = &report;
        assert_eq!(__a, __b, "{tag}");
        server.abort();
        let bodies =
            bodies_len(&bodies, 1, "only the child request hits the mock").expect("bodies");
        assert!(bodies[0].contains(wire));
    }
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
    let __a0 = &mut fx.store;
    let __a1 = &fx.sid;
    let __a2 = "call_1";
    let __a3 = subagent::PROMPT_NAME;
    let __a4 = &json!({"preset": "bad-worker", "task": "doomed thing"});
    let __a5 = &tctx;
    let __a6 = &p;
    let __a7 = &cancel;
    let err = prepare_agent_call(__a0, __a1, __a2, __a3, __a4, __a5, __a6, __a7, &setup).await;
    let Err(err) = err else {
        panic!("unresolvable template model must fail at spawn");
    };
    has(&err, "group/nope");
    has(&err, "bad-worker");
    assert_eq!(child_sessions(&fx.store, &fx.sid).len(), 0);
}
