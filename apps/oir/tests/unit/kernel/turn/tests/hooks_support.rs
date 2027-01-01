use super::*;
use crate::kernel::hooks::HookSpec;
pub(crate) use crate::kernel::mcp::tests::fixtures::hook_script;
pub(crate) fn hook(event: HookEvent, command: String) -> HookSpec {
    crate::kernel::mcp::tests::fixtures::hook_spec(event, command)
}
