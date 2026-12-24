/// Heap cap of one codemode sandbox (oi's codemode_mem_mb default).
pub const DEFAULT_MEMORY_LIMIT_BYTES: usize = 64 * 1024 * 1024;

/// Wall-clock budget of one codemode script (oi's codemode_ms default).
pub const DEFAULT_TIMEOUT_MS: u64 = 60_000;

/// Resource limits for one `execute` call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// quickjs heap cap in bytes.
    pub memory_limit_bytes: usize,
    /// wall-clock budget in milliseconds.
    pub timeout_ms: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            memory_limit_bytes: DEFAULT_MEMORY_LIMIT_BYTES,
            timeout_ms: DEFAULT_TIMEOUT_MS,
        }
    }
}
