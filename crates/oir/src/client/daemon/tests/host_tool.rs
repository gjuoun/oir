use std::collections::BTreeMap;

use super::tool_defs;
use crate::client::daemon::shared::Shared;
use crate::client::daemon::test_support::TempTree;
use crate::kernel::config::CliOverrides;

#[test]
fn tool_defs_lists_the_six_host_tools() {
    let tree = TempTree::new("oir-host-tool", "defs");
    let config = serde_json::json!({
        "model": "m/one",
        "providers": {"p": {"api": "openai-compatible", "base_url": "http://127.0.0.1:9/v1", "api_key": "k"}},
        "models": {"m/one": {"provider": "p"}},
    })
    .to_string();
    std::fs::write(tree.cfg().join("config.json"), config).unwrap();
    let env = BTreeMap::from([
        (
            "OIR_CONFIG_DIR".to_string(),
            tree.cfg().display().to_string(),
        ),
        ("HOME".to_string(), tree.home().display().to_string()),
    ]);
    let shared = Shared::default();
    let cfg = shared
        .config(tree.work(), &CliOverrides::default(), &env)
        .unwrap();
    let tools = tool_defs(&cfg);
    let names: Vec<&str> = tools
        .iter()
        .filter_map(|tool| tool["name"].as_str())
        .collect();
    assert_eq!(
        names,
        [
            "agent_prompt",
            "agent_steer",
            "agent_kill",
            "peer_prompt",
            "peer_steer",
            "peer_kill",
        ]
    );
    for tool in &tools {
        assert!(
            tool["description"]
                .as_str()
                .is_some_and(|description| !description.is_empty()),
            "tool {tool} needs a description"
        );
        assert_eq!(tool["inputSchema"]["type"], "object");
    }
}
