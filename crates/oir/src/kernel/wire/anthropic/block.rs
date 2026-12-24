#[derive(Debug, Clone, PartialEq)]
pub(super) enum Block {
    Text,
    Thinking,
    ToolUse {
        id: String,
        name: String,
        args_json: String,
        input: serde_json::Value,
    },
}
