use serde_json::json;

use super::mock::{
    MockServer, TempTree, anthropic_text, completions_text, gemini_text, responses_text,
    run_oir_with,
};

fn dispatch_server() -> MockServer {
    MockServer::start(|_, path, _| {
        if path.ends_with("/responses") {
            responses_text("ok")
        } else if path.ends_with("/messages") {
            anthropic_text("ok")
        } else if path.contains(":streamGenerateContent") {
            gemini_text("ok")
        } else {
            completions_text("ok")
        }
    })
}

fn write_config(tree: &TempTree, base_url: &str, model: &str, credential_api: &str) {
    let cfg = json!({
        "model": model,
        "providers": {
            "acme": {"api": "openai-compatible", "base_url": base_url, "api_key": "test-key"},
            "openai": {"api": "responses", "base_url": base_url, "api_key": "test-key"},
            "anthropic": {"api": "anthropic", "base_url": base_url, "api_key": "test-key"},
            "gemini": {"api": "gemini", "base_url": base_url, "api_key": "test-key"},
            "envprov": {"api": credential_api, "base_url": base_url, "api_key": "${OIR65_E2E_KEY}"}
        },
        "models": {
            "group/flash": {"provider": "acme"},
            "gpt-5": {"provider": "openai", "fast": "service_tier"},
            "claude-sonnet-4-5": {"provider": "anthropic", "fast": "speed"},
            "gemini-2.5-pro": {"provider": "gemini"},
            "env-model": {"provider": "envprov"}
        }
    });
    tree.write("cfg/config.json", &cfg.to_string());
}

#[test]
fn config_models_unknown_model_lists_known() {
    let tree = TempTree::new("models-unknown");
    let server = dispatch_server();
    write_config(
        &tree,
        &server.base_url(),
        "group/flash",
        "openai-compatible",
    );
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &["-p", "-m", "nope-model", "hi"],
        &[("OIR65_E2E_KEY", "env-secret-42")],
        &[],
    );
    assert!(
        !out.success,
        "stdout: {} stderr: {}",
        out.stdout, out.stderr
    );
    let combined = format!("{} {}", out.stdout, out.stderr);
    assert!(combined.contains("nope-model"), "{combined}");
    assert!(combined.contains("group/flash"), "{combined}");
    assert!(combined.contains("gpt-5"), "{combined}");
    assert_eq!(server.request_count(), 0);
}

#[test]
fn config_models_four_apis_hit_correct_paths() {
    let cases: &[(&str, &str)] = &[
        ("group/flash", "/chat/completions"),
        ("claude-sonnet-4-5", "/messages"),
        ("gpt-5", "/responses"),
        (
            "gemini-2.5-pro",
            "/models/gemini-2.5-pro:streamGenerateContent",
        ),
    ];
    for (model, suffix) in cases {
        let tree = TempTree::new("models-four");
        let server = dispatch_server();
        write_config(&tree, &server.base_url(), model, "openai-compatible");
        let out = run_oir_with(
            &tree,
            &tree.work(),
            &server,
            &["-p", "-m", model, "hi", "--output-format", "json"],
            &[("OIR65_E2E_KEY", "env-secret-42")],
            &[],
        );
        assert!(
            out.success,
            "{model} stdout: {} stderr: {}",
            out.stdout, out.stderr
        );
        let reqs = server.requests();
        assert_eq!(reqs.len(), 1, "{model}");
        assert!(
            reqs[0].path.contains(suffix),
            "{model} path {} must contain {suffix}",
            reqs[0].path
        );
    }
}

#[test]
fn config_models_api_key_env_reaches_wire_headers() {
    let cases: &[(&str, &str, &str)] = &[
        ("openai-compatible", "authorization", "Bearer env-secret-42"),
        ("anthropic", "x-api-key", "env-secret-42"),
        ("gemini", "x-goog-api-key", "env-secret-42"),
        ("responses", "authorization", "Bearer env-secret-42"),
    ];
    for (api, header, expected) in cases {
        let tree = TempTree::new("models-envkey");
        let server = dispatch_server();
        write_config(&tree, &server.base_url(), "env-model", api);
        let out = run_oir_with(
            &tree,
            &tree.work(),
            &server,
            &["-p", "-m", "env-model", "hi", "--output-format", "json"],
            &[("OIR65_E2E_KEY", "env-secret-42")],
            &[],
        );
        assert!(
            out.success,
            "{api} stdout: {} stderr: {}",
            out.stdout, out.stderr
        );
        assert_eq!(
            server.last_header(header).as_deref(),
            Some(*expected),
            "{api} {header}"
        );
    }
}

#[test]
fn config_models_api_key_env_missing_fails_without_request() {
    let tree = TempTree::new("models-envmissing");
    let server = dispatch_server();
    write_config(&tree, &server.base_url(), "env-model", "openai-compatible");
    let out = run_oir_with(
        &tree,
        &tree.work(),
        &server,
        &["-p", "-m", "env-model", "hi", "--output-format", "json"],
        &[],
        &["OIR65_E2E_KEY"],
    );
    assert!(
        !out.success,
        "stdout: {} stderr: {}",
        out.stdout, out.stderr
    );
    let combined = format!("{} {}", out.stdout, out.stderr);
    assert!(
        combined.contains("environment variable OIR65_E2E_KEY is not set"),
        "{combined}"
    );
    assert_eq!(server.request_count(), 0);
}
