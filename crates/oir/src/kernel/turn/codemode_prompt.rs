use crate::kernel::codemode;
use crate::kernel::llm::ToolDef;

/// Byte budget for the rendered <codemode> block; overflow tools collapse to
/// a name-only line so a large MCP catalog cannot dominate the prompt.
pub(crate) const SECTION_MAX_BYTES: usize = 16_000;

const PREAMBLE: &str =
    "The codemode tool is the only tool declared to you. Every other tool is callable
only from inside a codemode script as tools.<name>(args) (or tools.call(name, args)),
returning a Promise; batch independent calls with Promise.all.
type ToolResult = string | { text: string; images: { media_type: string; data: string }[] };
Each call resolves to a ToolResult: the tool's text, or — when the tool produced images — { text, images }. Returning an image-bearing value (or inspecting it with inspect(value)) puts its images in front of the model.";

/// Render the <codemode> block: preamble, one per-tool documented block
/// (heading + description + fenced TS declaration) per reachable tool, and
/// a name-only overflow line after the byte budget is spent.
pub(crate) fn section(defs: &[ToolDef]) -> String {
    let mut out = format!("<codemode>\n{PREAMBLE}\n");
    let mut used = out.len() + "</codemode>".len();
    let blocks = codemode::documented_declarations(defs);
    let mut omitted: Vec<&str> = Vec::new();
    for (def, block) in defs.iter().zip(blocks) {
        if !omitted.is_empty() {
            omitted.push(&def.name);
            continue;
        }
        let cost = block.len() + 1;
        if used + cost > SECTION_MAX_BYTES {
            omitted.push(&def.name);
        } else {
            out.push_str(&block);
            out.push('\n');
            used += cost;
        }
    }
    if !omitted.is_empty() {
        out.push_str("Signatures omitted for length: ");
        out.push_str(&omitted.join(", "));
        out.push('\n');
    }
    out.push_str("</codemode>");
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn builtins() -> Vec<ToolDef> {
        crate::tools::specs()
            .into_iter()
            .map(|spec| ToolDef::new(spec.name, spec.description, spec.schema))
            .collect()
    }

    #[test]
    fn section_lists_reachable_tools() {
        let mut defs = builtins();
        defs.push(ToolDef::new(
            "mcp__slim__tools_search",
            "Search tools",
            json!({
                "type": "object",
                "properties": {
                    "$name": {"type": "string"},
                    "query": {"type": "string"}
                },
                "required": ["$name"]
            }),
        ));
        let rendered = section(&defs);
        for needle in [
            "<codemode>",
            "</codemode>",
            "The codemode tool is the only tool declared to you.",
            "Promise.all",
            "type ToolResult = string | { text: string; images: { media_type: string; data: string }[] };",
            "the tool's text, or — when the tool produced images — { text, images }",
            "inspect(value)",
            "read(path: string, limit?: number, offset?: number): Promise<ToolResult>",
            "agent(task: string, background?: boolean, context?: \"fresh\"|\"fork\", description?: string, isolation?: \"none\"|\"worktree\", output_schema?: object): Promise<ToolResult>",
            "mcp__slim__tools_search($name: string, query?: string): Promise<ToolResult>",
            "### `read`",
            "Read a text file",
            "codemode tool declaration:",
            "declare const tools: { read(path: string",
            "### `mcp__slim__tools_search`",
            "Search tools",
        ] {
            assert!(
                rendered.contains(needle),
                "missing {needle:?} in {rendered}"
            );
        }
        assert!(!rendered.contains("Signatures omitted for length:"));
        let forbidden = concat!("all", "Settled");
        assert!(
            !rendered.contains(forbidden),
            "section must not mention {forbidden}: {rendered}"
        );
    }

    #[test]
    fn section_budget_collapses_overflow() {
        let names: Vec<String> = (0..300).map(|i| format!("tool_{i:03}")).collect();
        let defs: Vec<ToolDef> = names
            .iter()
            .map(|name| {
                let long_param = format!("argument_{}_pad{}", name, "x".repeat(90));
                ToolDef::new(
                    name.clone(),
                    "synthetic",
                    json!({
                        "type": "object",
                        "properties": { long_param: {"type": "string"} },
                        "required": []
                    }),
                )
            })
            .collect();
        let rendered = section(&defs);
        assert!(
            rendered.contains("Signatures omitted for length:"),
            "overflow line missing ({} bytes)",
            rendered.len()
        );
        assert!(
            rendered.contains("tool_299"),
            "late tool name omitted but not listed"
        );
        assert!(
            rendered.contains("tool_000("),
            "first tool declaration should fit"
        );
        assert!(
            rendered.len() < SECTION_MAX_BYTES + 4_000,
            "section {} bytes too large",
            rendered.len()
        );
    }
}
