use super::tool_defs;

#[test]
fn tool_defs_lists_the_six_host_tools() {
    let tools = tool_defs();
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

#[test]
fn tool_defs_are_static_without_config_lists() {
    let tools = tool_defs();
    let text = serde_json::to_string(&tools).expect("json");
    assert!(!text.contains("Available presets"), "{text}");
    assert!(!text.contains("Available peers"), "{text}");
    for tool in &tools {
        let description = tool["description"].as_str().expect("description");
        if description.contains("Delegate a self-contained task") {
            assert!(description.contains("<oir-mcp> prompt"), "{description}");
        }
    }
    let agent = tools
        .iter()
        .find(|tool| tool["name"] == "agent_prompt")
        .expect("agent_prompt");
    let preset = &agent["inputSchema"]["properties"]["preset"];
    assert_eq!(preset["type"], "string");
    assert!(preset.get("enum").is_none(), "{preset}");
    let peer = tools
        .iter()
        .find(|tool| tool["name"] == "peer_prompt")
        .expect("peer_prompt");
    let peer_prop = &peer["inputSchema"]["properties"]["peer"];
    assert_eq!(peer_prop["type"], "string");
    assert!(peer_prop.get("enum").is_none(), "{peer_prop}");
}
