use super::*;

/// Async entry for MCP tool calls (`mcp__<server>__<tool>`): routes through
/// the startup catalog, gates as `ToolClass::Remote`, then calls the
/// supervisor. Unknown names return the builtin-shaped unknown-tool error.
pub async fn execute_mcp_tool_use(
    id: &str,
    name: &str,
    input: &Value,
    gate: &GateCtx,
    mcp: Option<&Arc<Supervisor>>,
) -> ToolResultPayload {
    let catalog_names: Vec<String> = mcp.map_or_default(|sup| {
        sup.catalog()
            .iter()
            .map(|t| mcp::wire_name(&t.server, &t.name))
            .collect()
    });
    let Some(sup) = mcp else {
        return unknown_mcp_tool(id, name, &catalog_names);
    };
    let Some((server, tool)) = mcp::parse_wire_name(name) else {
        return unknown_mcp_tool(id, name, &catalog_names);
    };
    if !catalog_names.iter().any(|known| known == name) {
        return unknown_mcp_tool(id, name, &catalog_names);
    }
    let verdict = gate::check(gate, ToolClass::Remote, name, input);
    if verdict.decision != Decision::Allow {
        return verdict_error_payload(id, name, &verdict);
    }
    match sup.call_tool(server, tool, input.clone()).await {
        Ok(out) => ToolResultPayload {
            tool_use_id: id.to_owned(),
            name: name.to_owned(),
            content: out.content,
            is_error: out.is_error,
            images: Vec::new(),
        },
        Err(message) => ToolResultPayload::error(id, name, message),
    }
}

fn unknown_mcp_tool(id: &str, name: &str, catalog_names: &[String]) -> ToolResultPayload {
    ToolResultPayload::error(
        id,
        name,
        format!(
            "unknown tool '{}'; available: {}",
            name,
            catalog_names.join(", ")
        ),
    )
}
