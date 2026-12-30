use super::mock::{MockServer, TempTree, completions_text, run_oir};

#[test]
fn config_bind_removed_keys_e2e() {
    let tree = TempTree::new("removed-keys");
    for (key, body) in [
        ("budget_usd", r#"{"model":"group/flash","budget_usd":1.5}"#),
        (
            "auto_mode",
            r#"{"model":"group/flash","auto_mode":{"model":"reviewer"}}"#,
        ),
        ("max_steps", r#"{"model":"group/flash","max_steps":1}"#),
        (
            "prompt_cache",
            r#"{"model":"group/flash","prompt_cache":"1h"}"#,
        ),
        (
            "subagent_max_depth",
            r#"{"model":"group/flash","subagent_max_depth":2}"#,
        ),
    ] {
        tree.write("cfg/config.json", body);
        let server = MockServer::start(|_, _, _| completions_text("ok"));
        let out = run_oir(&tree, &tree.work(), &server, &["-p", "hi"]);
        assert!(!out.success, "{key} must be rejected: {}", out.stdout);
        assert!(
            out.stderr.contains(key) && out.stderr.contains("removed"),
            "{key} error: {}",
            out.stderr
        );
        assert_eq!(
            server.request_count(),
            0,
            "{key} must fail before calling the model"
        );
    }
}
