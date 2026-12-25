/// Heap cap of one codemode sandbox (oi's codemode_mem_mb default).
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// Resource limits for one `execute` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// quickjs heap cap in bytes.
    pub memory_limit_bytes: usize,
    /// wall-clock budget in milliseconds; `None` (the default) means no
    /// wall-clock deadline — only cancellation interrupts the script.
    pub timeout_ms: Option<u64>,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
            timeout_ms: None,
        }
    }
}
