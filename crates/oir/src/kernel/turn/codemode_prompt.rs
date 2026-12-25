use crate::kernel::codemode;
use crate::kernel::llm::ToolDef;

/// Byte budget for the rendered <codemode> block; overflow tools collapse to
/// a name-only line so a large MCP catalog cannot dominate the prompt.
pub(crate) const SECTION_MAX_BYTES: usize = 16_000;

const PREAMBLE: &str =
    "The codemode tool is the only tool declared to you. Every other tool is callable
only from inside a codemode script as tools.<name>(args) (or tools.call(name, args)),
returning a Promise that resolves to the tool's string result; batch independent calls with Promise.all.";

/// Render the <codemode> block: preamble, the blocks note, one documented
/// block (heading + description) per reachable tool, a name-only overflow
/// line after the byte budget is spent, and one types block declaring the
/// tools whose blocks were included.
pub(crate) fn section(defs: &[ToolDef]) -> String {
    let mut out = format!("<codemode>\n{PREAMBLE}\n{}\n", codemode::BLOCKS_NOTE);
    let mut used = out.len()
        + "\n</codemode>".len()
        + codemode::types_block(std::iter::empty::<&ToolDef>()).len();
    let blocks = codemode::documented_declarations(defs);
    let mut omitted: Vec<&str> = Vec::new();
    let mut included: Vec<&ToolDef> = Vec::new();
    for (def, block) in defs.iter().zip(blocks) {
        if !omitted.is_empty() {
            omitted.push(&def.name);
            continue;
        }
        let cost = block.len() + 2 + codemode::tool_line(def).len();
        if used + cost > SECTION_MAX_BYTES {
            omitted.push(&def.name);
        } else {
            out.push_str(&block);
            out.push_str("\n\n");
            used += cost;
            included.push(def);
        }
    }
    if !omitted.is_empty() {
        out.push_str("Signatures omitted for length: ");
        out.push_str(&omitted.join(", "));
        out.push('\n');
    }
    out.push_str(&codemode::types_block(included));
    out.push_str("\n</codemode>");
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
            "// __block.<name>",
            "blocks.<name>.path",
            "declare const blocks: Record<string, { name: string; text: string; path: string }>;",
            "Tool argument types. Call each tool with one object argument",
            "  read: (args: { path: string; end_line?: number; start_line?: number }) => Promise<ToolResult>;",
            "  agent: (args: { task: string;",
            "  mcp__slim__tools_search: (args: { $name: string; query?: string }) => Promise<ToolResult>;",
            "### `read`",
            "Read a text file",
            "### `mcp__slim__tools_search`",
            "Search tools",
        ] {
            assert!(
                rendered.contains(needle),
                "missing {needle:?} in {rendered}"
            );
        }
        assert_eq!(rendered.matches("declare const tools:").count(), 1);
        assert!(!rendered.contains("codemode tool declaration:"));
        assert!(rendered.ends_with("};\n```\n</codemode>"), "{rendered}");
        assert!(!rendered.contains("Signatures omitted for length:"));
        assert!(
            rendered.len() <= SECTION_MAX_BYTES,
            "section {} bytes over budget {SECTION_MAX_BYTES}",
            rendered.len()
        );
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
            rendered.contains("  tool_000: (args: "),
            "first tool type should fit"
        );
        assert!(
            !rendered.contains("  tool_299: "),
            "omitted tool must not get a type member"
        );
        assert!(
            rendered.len() < SECTION_MAX_BYTES + 4_000,
            "section {} bytes too large",
            rendered.len()
        );
    }
}
