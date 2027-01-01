use super::*;
pub(crate) fn seed_compaction_history(
    fx: &mut Fixture,
    user_text: &str,
    tool_path: &str,
    content: &str,
) -> store::Event {
    seed_append(fx, kind::USER, &agent::user_payload(user_text)).expect("seed user");
    seed_append(
        fx,
        kind::ASSISTANT,
        &json!({"content":[{"type":"tool_use","id":"old_call","name":"read","input":{"path":tool_path}}]})
            .to_string(),
    )
    .expect("seed assistant");
    let payload =
        json!({"tool_use_id":"old_call","name":"read","content":content,"is_error":false,})
            .to_string();
    seed_append(fx, kind::TOOL_RESULT, &payload).expect("seed tool result");
    fx.store
        .append(
            &fx.sid,
            kind::ASSISTANT,
            r#"{"content":[{"type":"text","text":"done earlier"}],"stop_reason":"end_turn"}"#,
            AppendOptions::default(),
        )
        .expect("seed final assistant")
}
pub(crate) fn mcp_def(server: &str, name: &str, description: &str) -> McpToolDef {
    McpToolDef {
        server: server.to_owned(),
        name: name.to_owned(),
        description: description.to_owned(),
        input_schema: json!({"type": "object"}),
    }
}
pub(crate) fn job_spec(
    id: &str,
    kind: jobs::JobKind,
    state: jobs::JobState,
    owner: &str,
) -> jobs::JobSpec {
    jobs::JobSpec {
        id: id.to_owned(),
        kind,
        state,
        name: String::new(),
        notify: true,
        owner_sid: owner.to_owned(),
        timeout_ms: None,
    }
}
pub(crate) fn tool_names(setup: &TurnSetup) -> Vec<String> {
    tool_defs_for(setup).into_iter().map(|d| d.name).collect()
}
