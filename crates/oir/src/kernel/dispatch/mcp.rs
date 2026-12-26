use super::*;

/// Async entry for MCP tool calls (`mcp__<server>__<tool>`): routes through
/// the startup catalog, then calls the supervisor. Unknown names return
/// the builtin-shaped unknown-tool error. Oversized results are spilled by
/// the same per-tool policy as builtin tools ([`crate::tools::policy_for`]),
/// which also covers `tools.mcp__*` calls inside codemode (both paths go
/// through this function).
pub async fn execute_mcp_tool_use(
    id: &str,
    name: &str,
    input: &Value,
    mcp: Option<&Arc<Supervisor>>,
    ctx: &ToolCtx,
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
    match sup.call_tool(server, tool, input.clone()).await {
        Ok(out) => {
            let out = tools::spill_if_needed(
                name,
                tools::ToolOutput {
                    content: out.content,
                    is_error: out.is_error,
                    change: None,
                    images: Vec::new(),
                },
                ctx,
            );
            ToolResultPayload {
                tool_use_id: id.to_owned(),
                name: name.to_owned(),
                content: out.content,
                is_error: out.is_error,
                images: Vec::new(),
                stats: crate::kernel::stats::InnerStats::default(),
            }
        }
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
