//! agy: `call_mcp_tool { ServerName, ToolName, Arguments }`.

use crate::kernel::turn::mcp_prompt::SERVER_NAME;

use super::HostHarness;

pub(super) struct Agy;

impl HostHarness for Agy {
    fn call(&self, tool: &str, args: &str) -> String {
        format!(
            "call_mcp_tool {{ ServerName: \"{SERVER_NAME}\", ToolName: \"{tool}\", Arguments: {args} }}"
        )
    }

    fn intro(&self) -> String {
        format!(
            "Calling form (harness: agy): `call_mcp_tool {{ ServerName: \"{SERVER_NAME}\", ToolName: \"<tool>\", Arguments: {{ ... }} }}`; the Arguments object is the tool's input."
        )
    }
}
