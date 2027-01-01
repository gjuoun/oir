use super::mock::{MockServer, RunOutcome, TempTree, ok_mock, run_env};
use serde_json::json;
fn write_config(tree: &TempTree, base_url: &str, model: &str, credential_api: &str) {
    let mut providers = serde_json::Map::new();
    for (name, api) in [
        ("acme", "openai-compatible"),
        ("openai", "responses"),
        ("anthropic", "anthropic"),
        ("gemini", "gemini"),
        ("envprov", credential_api),
    ] {
        let key = if name == "envprov" {
            "${OIR65_E2E_KEY}"
        } else {
            "test-key"
        };
        providers.insert(
            name.to_owned(),
            json!({"api": api, "base_url": base_url, "api_key": key}),
        );
    }
    let cfg = json!({"model":model, "providers":providers,
    "models":{"group/flash":{"provider":"acme"},
    "gpt-5":{"provider":"openai","fast":"service_tier"},
    "claude-sonnet-4-5":{"provider":"anthropic","fast":"speed"},
    "gemini-2.5-pro":{"provider":"gemini"}, "env-model":{"provider":"envprov"}}});
    tree.write("cfg/config.json", &cfg.to_string());
}
fn run_model(
    tree: &TempTree,
    server: &MockServer,
    model: &str,
    set_env: &[(&str, &str)],
    remove_env: &[&str],
) -> RunOutcome {
    run_env(
        tree,
        server,
        &["-p", "-m", model, "hi", "--output-format", "json"],
        set_env,
        remove_env,
    )
}
fn combined(out: &RunOutcome) -> String {
    format!("{} {}", out.stdout, out.stderr)
}
#[allow(clippy::type_complexity)]
#[test]
fn config_models_failure_cases_make_no_request() {
    // (case, tag, model, credential api, set_env, remove_env, required needles)
    let __t3 = &["nope-model", "group/flash", "gpt-5"];
    let __t4 = &[("OIR65_E2E_KEY", "env-secret-42")];
    let __t5 = "models-unknown";
    let __t0 = &["environment variable OIR65_E2E_KEY is not set"];
    let __t1 = "models-envmissing";
    let __t2 = &["OIR65_E2E_KEY"];
    let cases: &[(&str, &str, &str, &[(&str, &str)], &[&str], &[&str])] = &[
        ("unknown-model", __t5, "nope-model", __t4, &[], __t3),
        ("env-key-missing", __t1, "env-model", &[], __t2, __t0),
    ];
    for (name, tag, model, set_env, remove_env, needles) in cases {
        let tree = TempTree::new(tag);
        let server = ok_mock();
        write_config(&tree, &server.base_url(), model, "openai-compatible");
        let set: Vec<(&str, &str)> = set_env.to_vec();
        let rem: Vec<&str> = remove_env.to_vec();
        // The unknown-model case ran without --output-format json originally
        // (json mode swallows the validation error); keep its exact shape.
        let out = if *name == "unknown-model" {
            run_env(&tree, &server, &["-p", "-m", model, "hi"], &set, &rem)
        } else {
            run_model(&tree, &server, model, &set, &rem)
        };
        let __a = !out.success;
        assert!(__a, "{name}: stdout: {} stderr: {}", out.stdout, out.stderr);
        let text = combined(&out);
        for needle in *needles {
            assert!(text.contains(needle), "{name}: {text}");
        }
        assert_eq!(server.request_count(), 0, "{name}");
    }
}
#[test]
fn config_models_four_apis_hit_correct_paths() {
    for (model, suffix) in [
        ("group/flash", "/chat/completions"),
        ("claude-sonnet-4-5", "/messages"),
        ("gpt-5", "/responses"),
        (
            "gemini-2.5-pro",
            "/models/gemini-2.5-pro:streamGenerateContent",
        ),
    ] {
        let tree = TempTree::new("models-four");
        let server = ok_mock();
        write_config(&tree, &server.base_url(), model, "openai-compatible");
        let __a0 = &tree;
        let __a1 = &server;
        let __a2 = model;
        let out = run_model(__a0, __a1, __a2, &[("OIR65_E2E_KEY", "env-secret-42")], &[]);
        let __a = out.success;
        assert!(__a, "{model} stdout: {} stderr: {}", out.stdout, out.stderr);
        let reqs = server.requests();
        assert_eq!(reqs.len(), 1, "{model}");
        let __a = reqs[0].path.contains(suffix);
        assert!(__a, "{model} path {} must contain {suffix}", reqs[0].path);
    }
}
#[test]
fn config_models_api_key_env_reaches_wire_headers() {
    for (api, header, expected) in [
        ("openai-compatible", "authorization", "Bearer env-secret-42"),
        ("anthropic", "x-api-key", "env-secret-42"),
        ("gemini", "x-goog-api-key", "env-secret-42"),
        ("responses", "authorization", "Bearer env-secret-42"),
    ] {
        let tree = TempTree::new("models-envkey");
        let server = ok_mock();
        write_config(&tree, &server.base_url(), "env-model", api);
        let __a0 = &tree;
        let __a1 = &server;
        let __a2 = "env-model";
        let out = run_model(__a0, __a1, __a2, &[("OIR65_E2E_KEY", "env-secret-42")], &[]);
        let __a = out.success;
        assert!(__a, "{api} stdout: {} stderr: {}", out.stdout, out.stderr);
        assert_eq!(
            server.last_header(header).as_deref(),
            Some(expected),
            "{api} {header}"
        );
    }
}
