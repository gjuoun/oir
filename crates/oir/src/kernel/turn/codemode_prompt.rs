use crate::kernel::codemode;
use crate::kernel::llm::ToolDef;

/// Byte budget for the rendered <codemode> block; overflow tools collapse to
/// a name-only line so a large MCP catalog cannot dominate the prompt.
pub(crate) const SECTION_MAX_BYTES: usize = 16_000;

const PREAMBLE: &str =
    "- **Tool surface** — the codemode tool is the only tool declared to you; every other tool is callable only from inside a codemode script as tools.<name>(args).
- **Results** — every call resolves to a string: success is the result, failure is `error: …`; a failed call never interrupts the script (only your own throw fails it) — on seeing `error: `, change approach.
- **Output** — show results with log({ ... }): each key becomes an XML tag inside a <log> block (nested objects nest, arrays repeat <item>, values are escaped). A returned value is logged too; only what you log reaches the caller.
- **Batching** — one script per phase: put every independent call known at this step in that one script (Promise.all), do not write one script per call; chain dependent calls inside the script instead of ending the turn to inspect intermediates. E.g.
```ts
const [a, b] = await Promise.all([tools.read({ path: \"x\" }), tools.read({ path: \"y\" })]);
log({ a, b });
```
- **Waiting** — a background bash job's completion or kill arrives as a <bash-result job-id=\"…\"> message on a later step; while a job is still running and you have nothing else to do, end your turn — the harness waits for it and resumes you.";

/// Render the <codemode> block: preamble prose, the blocks note, a name-only
/// overflow line after the byte budget is spent, and one trailing types block
/// declaring the blocks global and the reachable tools.
pub(crate) fn section(defs: &[ToolDef]) -> String {
    let mut out = format!("<codemode>\n{PREAMBLE}\n{}\n", codemode::BLOCKS_NOTE);
    let mut used = out.len()
        + "\n</codemode>".len()
        + codemode::types_block(std::iter::empty::<&ToolDef>()).len();
    let mut omitted: Vec<&str> = Vec::new();
    let mut included: Vec<&ToolDef> = Vec::new();
    for def in defs {
        if def.name == "codemode" {
            continue;
        }
        if !omitted.is_empty() {
            omitted.push(&def.name);
            continue;
        }
        let member = codemode::tool_line(def);
        let cost = member.len() + if included.is_empty() { 1 } else { 2 };
        if used + cost > SECTION_MAX_BYTES {
            omitted.push(&def.name);
        } else {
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
            "- **Tool surface** — the codemode tool is the only tool declared to you;",
            "Promise.all",
            "- **Batching** — one script per phase: put every independent call known at this step in that one script",
            "- **Waiting** — a background bash job's completion or kill arrives as a <bash-result job-id=\"…\"> message",
            "const [a, b] = await Promise.all([tools.read({ path: \"x\" }), tools.read({ path: \"y\" })]);",
            "log({ a, b });",
            "chain dependent calls inside the script instead of ending the turn to inspect intermediates.",
            "every call resolves to a string: success is the result, failure is `error: …`;",
            "a failed call never interrupts the script (only your own throw fails it)",
            "seeing `error: `, change approach.",
            "- **Raw text blocks** — wrap lines between `// __block.<name>` and `// __end__`",
            "blocks.<name>.path",
            "await tools.write({ path: \"notes.md\", content: blocks.notes.text });",
            "declare const blocks: Record<string, { name: string; text: string; path: string }>;",
            "Tool argument types. Call each tool with one object argument",
            "  read: (args: {\n    path: string;        // ",
            "    start_line?: number; // ",
            "  }) => Promise<string>;",
            "  agent: (args: {\n    task: string;",
            "  mcp__slim__tools_search: (args: {\n    $name: string;\n    query?: string;\n  }) => Promise<string>;",
            "/**",
            "Read a text file",
            "Search tools",
        ] {
            assert!(
                rendered.contains(needle),
                "missing {needle:?} in {rendered}"
            );
        }
        assert_eq!(rendered.matches("declare const tools:").count(), 1);
        // two example fences (blocks, batching) plus the trailing types block
        assert_eq!(rendered.matches("```ts").count(), 3);
        assert_eq!(rendered.matches("### ").count(), 0);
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
        assert!(!rendered.contains("codemode: (args:"), "{rendered}");
        assert!(rendered.contains("background?: boolean"), "{rendered}");
        assert!(rendered.contains("notify?: boolean"), "{rendered}");
        assert!(!rendered.contains("timeout_ms?:"), "{rendered}");
        for name in [
            "read",
            "media_read",
            "write",
            "edit",
            "bash",
            "process",
            "agent",
        ] {
            assert!(
                rendered.contains(&format!("  {name}: (args: ")),
                "missing {name}: {rendered}"
            );
        }
    }

    #[test]
    fn codemode_prompt_payload_excludes_codemode() {
        let payload = crate::kernel::codemode::all_tools_json(&builtins());
        assert!(!payload.contains("\"name\":\"codemode\""), "{payload}");
        let list: Vec<serde_json::Value> = serde_json::from_str(&payload).expect("payload json");
        assert_eq!(list.len(), 7, "{payload}");
        assert!(list.iter().any(|t| t["name"] == "read"), "{payload}");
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
