//! kiro (v3): the deferred resource-v2 tool `tool::<server>::<tool>`.

use crate::kernel::turn::mcp_prompt::SERVER_NAME;

use super::HostHarness;

pub(super) struct Kiro;

impl HostHarness for Kiro {
    fn call(&self, tool: &str, args: &str) -> String {
        format!("tool::{SERVER_NAME}::{tool} {args}")
    }

    fn intro(&self) -> String {
        format!(
            "Calling form (harness: kiro): the MCP tool `tool::{SERVER_NAME}::<tool>` from server `{SERVER_NAME}` (ACP title `@{SERVER_NAME}/<tool>`); it is deferred \u{2014} if its schema is not in context, first call the built-in `load_resource` with id `tool::{SERVER_NAME}::<tool>` to load the schema, then call the tool with the arguments object as its input."
        )
    }
}
