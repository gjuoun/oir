//! `<oir-mcp>` host system-prompt section (OIR-161): in host mode an
//! external harness is the main agent, so the `<codemode>` section is not
//! rendered at all — oir's delegation tools arrive over MCP instead.

use std::path::Path;

use crate::kernel::agent;
use crate::kernel::config::Config;

use super::project_context;
use super::prompt_sections;

/// Name of the MCP server registered with the harness (`oir mcp-serve`).
pub(crate) const SERVER_NAME: &str = "oir";

/// Calling convention of the host harness that receives the prompt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HarnessKind {
    /// agy: `call_mcp_tool { ServerName, ToolName, Arguments }`.
    Agy,
    /// Claude Code: the tool `mcp__<server>__<tool>` with its input object.
    Claude,
    /// kiro (v3): the deferred resource-v2 tool `tool::<server>::<tool>`,
    /// schema loaded via `load_resource` first; ACP title `@<server>/<tool>`.
    Kiro,
}

impl HarnessKind {
    /// Picks the calling form from the harness argv's program name:
    /// `kiro` → kiro, `claude` → Claude Code, anything else → agy.
    pub(crate) fn from_command(command: &[String]) -> Self {
        let prog = command.first().map_or("", String::as_str);
        let stem = Path::new(prog)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(prog)
            .to_ascii_lowercase();
        if stem.contains("kiro") {
            Self::Kiro
        } else if stem.contains("claude") {
            Self::Claude
        } else {
            Self::Agy
        }
    }
}

/// One tool call in the harness's calling form.
fn call(harness: HarnessKind, tool: &str, args: &str) -> String {
    match harness {
        HarnessKind::Agy => format!(
            "call_mcp_tool {{ ServerName: \"{SERVER_NAME}\", ToolName: \"{tool}\", Arguments: {args} }}"
        ),
        HarnessKind::Claude => format!("mcp__{SERVER_NAME}__{tool} {args}"),
        HarnessKind::Kiro => format!("tool::{SERVER_NAME}::{tool} {args}"),
    }
}

fn names(list: &[String]) -> String {
    if list.is_empty() {
        "none".to_owned()
    } else {
        list.join(", ")
    }
}

/// Renders `<oir-mcp>`: the six MCP delegation tools in the calling form
/// of `harness`, with the available preset and peer names injected.
pub(crate) fn section(harness: HarnessKind, presets: &[String], peers: &[String]) -> String {
    let (presets, peers) = (names(presets), names(peers));
    let intro = match harness {
        HarnessKind::Agy => format!(
            "Calling form (harness: agy): `call_mcp_tool {{ ServerName: \"{SERVER_NAME}\", ToolName: \"<tool>\", Arguments: {{ ... }} }}`; the Arguments object is the tool's input."
        ),
        HarnessKind::Claude => format!(
            "Calling form (harness: Claude Code): the tool `mcp__{SERVER_NAME}__<tool>` with the arguments object as its input."
        ),
        HarnessKind::Kiro => format!(
            "Calling form (harness: kiro): the MCP tool `tool::{SERVER_NAME}::<tool>` from server `{SERVER_NAME}` (ACP title `@{SERVER_NAME}/<tool>`); it is deferred \u{2014} if its schema is not in context, first call the built-in `load_resource` with tool_id `tool::{SERVER_NAME}::<tool>` to load the schema, then call the tool with the arguments object as its input."
        ),
    };
    let prompt_call = call(
        harness,
        "agent_prompt",
        "{ task: \"<complete instructions: goal, paths, constraints, what to report>\", preset: \"<preset>\", context: \"fresh\" }",
    );
    let steer_call = call(
        harness,
        "agent_steer",
        "{ task: \"<instructions>\", job_id: \"<id>\" }",
    );
    let kill_call = call(harness, "agent_kill", "{ job_id: \"<id>\" }");
    let peer_call = call(
        harness,
        "peer_prompt",
        "{ task: \"<self-contained task>\", peer: \"<peer name>\" }",
    );
    let peer_steer = call(
        harness,
        "peer_steer",
        "{ task: \"<instructions>\", job_id: \"<id>\" }",
    );
    let peer_kill = call(harness, "peer_kill", "{ job_id: \"<id>\" }");
    format!(
        "<oir-mcp>
File and shell work uses the host's native tools (not described here).
Delegation to oir's own subagents and peers goes through the MCP server
`{SERVER_NAME}`, which exposes exactly six tools. One tool per call; there is no
script to wrap and no `tools.<name>()` proxy. If a call returns an error,
change the call instead of resending it verbatim.

{intro}

- Start/continue a subagent job:
  {prompt_call}
  Arguments: task (required string), preset (required for a new job;
  available presets: {presets}; omit when continuing via job_id), job_id
  (optional: continue that finished job's session), context
  (\"fresh\" default | \"fork\", new jobs only).
  Always runs in the background: returns an ack with job_id at once; the
  report arrives later as a `[subagent job ...]` message. To continue a
  finished job, call again with its job_id. If it is still running, use
  agent_steer instead.
- Steer a running/queued subagent job:
  {steer_call}
- Cancel a subagent job's current turn: {kill_call}
  (session retained; idempotent when idle).

- Start/continue a peer job (external harness, or another oir session):
  {peer_call}
  Arguments: task (required), peer (template name, required for a new
  job — available peers: {peers}), job_id (continue a finished
  peer session). Pass peer XOR job_id, never both. Model/effort/mode
  come from the peer template, never from arguments. Always background:
  ack JSON at once, report arrives later as a `<peer-result>` message.
- Steer a running peer: {peer_steer}.
- Cancel a running peer's current turn: {peer_kill}.

Launch independent agent_prompt/peer_prompt calls in parallel in the
same turn; give parallel writers disjoint files. Use agent_prompt with
job_id to continue a finished job, agent_steer only while it runs;
feeding a running job a new agent_prompt is an error — steer it.
</oir-mcp>"
    )
}

/// Fully assembled host system prompt (first-prompt prefix): host base
/// preamble → host `<rules>` → `<oir-mcp>` → append →
/// `<project_context>` → `<cwd>`. Mirrors the root oir order; the
/// `<codemode>` section is never rendered.
pub(crate) fn host_system_prompt(cfg: &Config, harness: HarnessKind) -> String {
    let presets: Vec<String> = cfg
        .subagent_templates
        .iter()
        .map(|t| t.name.clone())
        .collect();
    let peers: Vec<String> = cfg.peer_templates.iter().map(|t| t.name.clone()).collect();
    let cwd = cfg.cwd.to_string_lossy();
    let mut out = agent::host_system_prompt();
    out.push_str("\n\n");
    out.push_str(&prompt_sections::host_rules_section());
    out.push_str("\n\n");
    out.push_str(&section(harness, &presets, &peers));
    if let Some(append) = cfg
        .append_system_prompt
        .as_deref()
        .filter(|a| !a.is_empty())
    {
        out.push_str("\n\n");
        out.push_str(append);
    }
    if let Some(context) = project_context::section(&cfg.cwd) {
        out.push_str("\n\n");
        out.push_str(&context);
    }
    out.push_str("\n\n");
    out.push_str(&prompt_sections::cwd_section(&cwd));
    out
}
