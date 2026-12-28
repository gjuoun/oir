//! Per-harness MCP calling forms for host mode: the <oir-mcp> prompt
//! intro and the call syntax of the six delegation tools must match how
//! the host harness exposes MCP tools.

use std::path::Path;

mod agy;
mod claude;
mod kiro;

/// Calling form of the host harness that receives the prompt.
pub(crate) trait HostHarness {
    /// One tool call in the harness's calling form.
    fn call(&self, tool: &str, args: &str) -> String;
    /// The calling-form sentence rendered in the <oir-mcp> section.
    fn intro(&self) -> String;
}

/// Picks the calling form from the harness argv's program name:
/// `kiro` → kiro, `claude` → Claude Code, anything else → agy.
pub(crate) fn from_command(command: &[String]) -> Box<dyn HostHarness> {
    let prog = command.first().map_or("", String::as_str);
    let stem = Path::new(prog)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(prog)
        .to_ascii_lowercase();
    if stem.contains("kiro") {
        Box::new(kiro::Kiro)
    } else if stem.contains("claude") {
        Box::new(claude::Claude)
    } else {
        Box::new(agy::Agy)
    }
}
