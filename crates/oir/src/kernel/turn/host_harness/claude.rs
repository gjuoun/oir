//! Claude Code: the flat tool `mcp__<server>__<tool>`.

use crate::kernel::turn::mcp_prompt::SERVER_NAME;

use super::HostHarness;

pub(super) struct Claude;

impl HostHarness for Claude {
    fn call(&self, tool: &str, args: &str) -> String {
        format!("mcp__{SERVER_NAME}__{tool} {args}")
    }

    fn intro(&self) -> String {
        format!(
            "Calling form (harness: Claude Code): the tool `mcp__{SERVER_NAME}__<tool>` with the arguments object as its input."
        )
    }
}
