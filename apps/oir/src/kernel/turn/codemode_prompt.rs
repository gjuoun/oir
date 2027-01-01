use crate::kernel::codemode;
use crate::kernel::llm::ToolDef;

const PREAMBLE: &str = concat!(
    "- **Tool surface** — codemode is the only declared tool; call every other tool from a codemode script as tools.<name>(args).\n",
    "- **Results** — every call resolves to a string: success is the result, failure is `error: …`; a failed call never interrupts the script (only your own throw fails it) — on seeing `error: `, change approach.\n",
    "- **Output** — show results with log({ ... }): each key becomes an XML tag inside a <log> block (nested objects nest, arrays repeat <item>, values are escaped). A returned value is logged too; only what you log reaches the caller. Keep the log small: page big files with read start_line/end_line and filter greps; everything you log is one tool_result, and output over 50 KB is spilled to a file with only a head/tail preview returned.\n",
    "- **Batching** — one script per phase: put every independent call known at this step in that script (Promise.all) and chain dependent calls inside it instead of ending the turn to inspect intermediates. A script with exactly one `tools.*` call costs a whole step: fold in every other independent call already known, and end the turn only when a result would change what the next call is.\n",
    "- **Background jobs** — launch anything that may take more than a few seconds (builds, tests, clippy, gates, installs) with `background: true` at once instead of blocking the foreground slot (30 s cap; known-long cargo/gate commands get a 5 s probe, then move to the background); never sleep-wait (a foreground sleep ≥ 2 s is rejected). A job's completion — bash <bash-result job-id=\"…\"> (with exit code and output tail: last 50 lines / ≤6,000 chars), subagent <agent-result job-id=\"…\" name=\"…\" outcome=\"…\">, peer <peer-result job-id=\"…\" name=\"…\" outcome=\"…\"> — arrives as a message with its output and resumes you even if you ended your turn. While a job runs, do other independent work or end the turn after at most one short status line — never spend a step whose only call is `tools.job_status`, never burn a step on a text-only waiting message, treat a `still running` answer as final, and never loop status or sleep. Do not end your turn idle right after launching one: finish every step that does not depend on it first, and run heavy jobs one at a time.\n",
    "- **Verify narrowly, gate once** — while iterating run only the targeted tests or checks for what you changed; run the repo's full gate (e.g. `bash scripts/check.sh`, or a single stage like `bash scripts/check.sh test`) once at the end, not after every edit, and do not re-run a check or command whose inputs did not change.\n",
    "- **Reuse, don't redo** — do not re-read a file you already read or edited this session unless it changed since that read; reuse the earlier output, and read only the changed window with start_line/end_line."
);

const TOOL_LOOKUP: &str = "- **Tool lookup** — tools are listed below by name and a one-line description. In a script, `api.get(\"name\")` returns the tool's full declaration (jsdoc + signature); `api.search(\"mcp__slim\")` lists the tools under a prefix (namespace) with short descriptions; `api.search(\"query\")` finds tools by keyword. `ALL_TOOLS` lists every callable tool.";

/// Tool lines for the codemode section: the description's first sentence,
/// with any trailing parenthetical dropped and a final period ensured.
fn short_description(description: &str) -> String {
    let text = description.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() {
        return String::new();
    }
    let bytes = text.as_bytes();
    let mut cut = text.len();
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'.' && (i + 1 == bytes.len() || bytes[i + 1].is_ascii_whitespace()) {
            cut = i;
            break;
        }
        if b == b':' && matches!(bytes.get(i + 1), Some(c) if c.is_ascii_whitespace()) {
            cut = i;
            break;
        }
        if b == b';' && i > 0 && bytes[i - 1] == b')' {
            cut = i;
            break;
        }
    }
    let mut s = text[..cut].trim();
    if s.ends_with(')')
        && let Some(open) = s.rfind(" (")
    {
        s = s[..open].trim_end();
    }
    let mut out = s.to_owned();
    if !out.ends_with(['.', '!', '?']) {
        out.push('.');
    }
    out
}

/// Worked examples for the rules above, kept in their own fence so rule lines
/// stay short and the section carries exactly one code block.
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

/// Render the <codemode> block: preamble prose, one-line name — short
/// description per reachable non-MCP tool, an MCP server list when any MCP
/// tools are reachable, and one examples fence. Signatures are not inlined;
/// the model fetches them on demand with `api.get(name)`.
pub(crate) fn section(defs: &[ToolDef]) -> String {
    let mut tools: Vec<String> = Vec::new();
    let mut servers: Vec<String> = Vec::new();
    for def in defs.iter().filter(|d| d.name != "codemode") {
        if let Some((server, _)) = crate::kernel::mcp::parse_wire_name(&def.name) {
            let line = format!("mcp__{server}");
            if !servers.contains(&line) {
                servers.push(line);
            }
            continue;
        }
        tools.push(format!(
            "  {} — {}",
            def.name,
            short_description(&def.description)
        ));
    }
    let mut out = format!(
        "<codemode>\n{PREAMBLE}\n{}\n{TOOL_LOOKUP}\n",
        codemode::BLOCKS_NOTE
    );
    if !tools.is_empty() {
        out.push_str("\n- **Tools**\n");
        out.push_str(&tools.join("\n"));
        out.push('\n');
    }
    if !servers.is_empty() {
        out.push_str("\n- **MCP Servers** — call their tools as mcp__<server>__<tool>; api.search(\"mcp__<server>\") lists a server's tools with short descriptions.\n");
        for server in &servers {
            out.push_str("  ");
            out.push_str(server);
            out.push('\n');
        }
    }
    out.push('\n');
    out.push_str(EXAMPLES);
    out.push_str("\n</codemode>");
    out
}

#[cfg(test)]
#[path = "../../../tests/unit/kernel/turn/codemode_prompt_tests.rs"]
mod tests;
