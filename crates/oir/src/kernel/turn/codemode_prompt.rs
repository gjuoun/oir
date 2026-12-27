use crate::kernel::codemode;
use crate::kernel::llm::ToolDef;

/// Byte budget for the rendered <codemode> block; overflow tools collapse to
/// a name-only line so a large MCP catalog cannot dominate the prompt.
pub(crate) const SECTION_MAX_BYTES: usize = 16_000;

const PREAMBLE: &str =
    "- **Tool surface** — the codemode tool is the only tool declared to you; every other tool is callable only from inside a codemode script as tools.<name>(args).
- **Results** — every call resolves to a string: success is the result, failure is `error: …`; a failed call never interrupts the script (only your own throw fails it) — on seeing `error: `, change approach.
- **Output** — show results with log({ ... }): each key becomes an XML tag inside a <log> block (nested objects nest, arrays repeat <item>, values are escaped). A returned value is logged too; only what you log reaches the caller. Keep the log small: page big files with read start_line/end_line and filter greps; everything you log is one tool_result, and output over 50 KB is spilled to a file with only a head/tail preview returned.
- **Batching** — one script per phase: put every independent call known at this step in that one script (Promise.all), do not write one script per call; chain dependent calls inside the script instead of ending the turn to inspect intermediates. A script with exactly one `tools.*` call costs a whole step: fold in every other independent call already known, chain dependent calls inside the script (await them in order), and end the turn only when a result would change what the next call even is.
- **Waiting** — a background bash job's completion arrives as a <bash-result job-id=\"…\"> message with its exit code and output tail, and the harness resumes you even if you ended your turn. Never spend a step whose only call is `tools.process status`, and never burn steps on text-only waiting announcements (r27 spent 40 of 302 steps on lone status calls and waiting texts): while a job runs, do other independent work in the same script (put a needed status last so it rides that step); with nothing else to do, end the turn after at most one short status line — the <bash-result> wakeup resumes you. If a status result says still running, treat it as final for that job: do not re-check it next step, and never loop status or sleep.
- **Long commands** — start anything expected to take more than a few seconds (builds, tests, clippy, repo gates, linters, installs) with background: true instead of blocking the foreground slot (30 s cap; known-long cargo/gate commands get a 5 s probe, then the job moves to the background); never sleep to wait for a job — end your turn and the harness resumes you (a foreground sleep ≥2 s is rejected).
- **Long jobs** — do not end your turn idle right after launching one: first finish every step that does not depend on its result (review the diff, write docs/report, run other targeted checks), and end the turn only when the next step genuinely needs the job's output. Launch known-long commands (full gate, full test suite, clippy/build matrices) with `background: true` at once instead of burning the 30 s blocking limit; never `sleep`-wait or poll for one. Run heavy jobs one at a time — do not overlap several gates/full suites/clippy matrices, and do not re-run a full suite or gate whose inputs are unchanged (the final gate already includes fmt/clippy/test, so a standalone full-suite run just before it is a duplicate): while iterating, verify with targeted tests for the changed area only, and run the full gate once at the end.
- **Reuse, don't redo** — do not re-read a file you already read or edited this session unless it changed since that read (r27 re-read some files 5-8 times); reuse the earlier output, and read only the changed window with start_line/end_line. Likewise do not re-run an unchanged command in a later step: run each fmt/clippy/test matrix once and the full gate once at the end, not the same matrix before it.
- **JS strings** — `tools.bash({ command })` takes a JavaScript string: in template literals `${VAR}` is JS interpolation (write `\\${VAR}` or a plain quoted string); never name a local `tools`, `log`, or `blocks` (they shadow the codemode globals); on `error: …` change the call instead of resending it verbatim.";

/// Worked examples for the rules above, kept in their own fence so rule lines
/// stay short and the section carries exactly two code blocks: this examples
/// block and the trailing types ("definition") block.
const EXAMPLES: &str = "- **Examples**
```ts
// independent calls in one script
const [a, b] = await Promise.all([tools.read({ path: \"x\" }), tools.read({ path: \"y\" })]);
log({ a, b });

// raw text blocks
// __block.notes
line one
line two
// __end__
await tools.write({ path: \"notes.md\", content: blocks.notes.text });
// __block.body
## Summary
- change one
// __end__
await tools.bash({ command: \"gh pr create --body-file \" + blocks.body.path });
```";

/// Render the <codemode> block: preamble prose, the blocks note, one
/// examples fence, a name-only overflow line after the byte budget is spent,
/// and one trailing types block declaring the blocks global and the reachable
/// tools.
pub(crate) fn section(defs: &[ToolDef]) -> String {
    let mut out = format!(
        "<codemode>\n{PREAMBLE}\n{}\n{EXAMPLES}\n",
        codemode::BLOCKS_NOTE
    );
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
            "- **Waiting** — a background bash job's completion arrives as a <bash-result job-id=\"…\"> message with its exit code and output tail, and the harness resumes you even if you ended your turn.",
            "Never spend a step whose only call is `tools.process status`",
            "40 of 302 steps on lone status calls and waiting texts",
            "A script with exactly one `tools.*` call costs a whole step",
            "end the turn only when a result would change what the next call even is",
            "- **Reuse, don't redo** — do not re-read a file you already read or edited this session unless it changed since that read",
            "- **JS strings** — `tools.bash({ command })` takes a JavaScript string: in template literals `${VAR}` is JS interpolation",
            "never name a local `tools`, `log`, or `blocks`",
            "do not end your turn idle right after launching one",
            "with `background: true` at once instead of burning the 30 s blocking limit",
            "never `sleep`-wait or poll for one",
            "Run heavy jobs one at a time",
            "run the full gate once at the end",
            "- **Examples**",
            "const [a, b] = await Promise.all([tools.read({ path: \"x\" }), tools.read({ path: \"y\" })]);",
            "log({ a, b });",
            "chain dependent calls inside the script instead of ending the turn to inspect intermediates.",
            "- **Long commands** — start anything expected to take more than a few seconds",
            "never sleep to wait for a job — end your turn and the harness resumes you",
            "every call resolves to a string: success is the result, failure is `error: …`;",
            "a failed call never interrupts the script (only your own throw fails it)",
            "seeing `error: `, change approach.",
            "- **Raw text blocks** — wrap lines between `// __block.<name>` and `// __end__`",
            "blocks.<name>.path",
            "await tools.write({ path: \"notes.md\", content: blocks.notes.text });",
            "declare const blocks: Record<string, { name: string; text: string; path: string }>;",
            "- **Tool types**",
            "  read: (args: {\n    path: string;        // ",
            "    start_line?: number; // ",
            "  }) => Promise<string>;",
            "  agent_prompt: (args: {",
            "  agent_steer: (args: {",
            "  agent_kill: (args: {",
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
        // exactly two code blocks: examples and the trailing types block
        assert_eq!(rendered.matches("```ts").count(), 2);
        let no_eg = concat!("E.", "g.");
        assert!(!rendered.contains(no_eg), "{rendered}");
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
            "agent_prompt",
            "agent_steer",
            "agent_kill",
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
        assert_eq!(list.len(), 9, "{payload}");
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
