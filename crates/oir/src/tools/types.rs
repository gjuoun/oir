use std::path::PathBuf;

use serde_json::Value;

use crate::kernel::types::ToolClass;

/// The most tool output that goes back to the model whole (bytes); a longer
/// result is spilled to a file and previewed.
pub const MAX_OUTPUT: usize = 30_000;

/// A file a write or edit changed: what it held before (for rewinding the
/// workspace with the conversation) and after (to detect later edits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileChange {
    /// Canonical absolute path.
    pub path: PathBuf,
    /// Previous contents; `None` when the file did not exist.
    pub before: Option<String>,
    /// Contents after the tool ran.
    pub after: String,
}

/// An image a tool returns for the model: a media type (e.g. "image/png")
/// and the base64-encoded bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageBlock {
    pub media_type: String,
    pub data: String,
}

/// What a tool returns to the dispatcher.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutput {
    pub content: String,
    pub is_error: bool,
    pub change: Option<FileChange>,
    /// Images the model should see (a read of an image file); empty unless
    /// the tool produced one.
    pub images: Vec<ImageBlock>,
}

impl ToolOutput {
    pub fn ok(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: false,
            change: None,
            images: Vec::new(),
        }
    }

    pub fn err(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            is_error: true,
            change: None,
            images: Vec::new(),
        }
    }
}

/// What a tool call needs to resolve paths and spill oversized output.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolCtx {
    pub cwd: PathBuf,
    /// Optional data directory; with `session` it selects where oversized
    /// output is spilled.
    pub data_dir: Option<PathBuf>,
    /// Optional session id; with `data_dir` it selects where oversized output
    /// is spilled.
    pub session: Option<String>,
    /// Default bash deadline in ms from config (`bash_timeout_ms`); None keeps
    /// the built-in 120_000. An explicit call `timeout_ms` still wins.
    pub bash_timeout_ms: Option<u32>,
}

/// One built-in tool in the model-facing registry.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: &'static str,
    pub description: &'static str,
    /// JSON schema for the tool's input object.
    pub schema: Value,
    pub class: ToolClass,
}
