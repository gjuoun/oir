//! Report files on disk (OIR-117): a finished report is written to
//! `<temp_dir>/oir/agent-<8hex>-report.md` (same root as tool-output).

use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use sha2::{Digest, Sha256};

static SEQ: AtomicU64 = AtomicU64::new(0);

/// 8 lowercase hex chars derived from time, pid and a process-wide counter.
fn tag() -> String {
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let seed = format!("{nanos}-{}-{seq}", std::process::id());
    let digest = Sha256::digest(seed.as_bytes());
    let mut hex = String::with_capacity(8);
    for byte in &digest[..4] {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Writes a non-empty report to `<temp_dir>/oir/agent-<8hex>-report.md` and
/// returns its absolute path. Empty text or any I/O failure returns None so
/// the turn is never affected.
pub fn write_report(text: &str) -> Option<String> {
    if text.trim().is_empty() {
        return None;
    }
    let dir = std::env::temp_dir().join("oir");
    std::fs::create_dir_all(&dir).ok()?;
    let path = dir.join(format!("agent-{}-report.md", tag()));
    std::fs::write(&path, text.as_bytes()).ok()?;
    Some(path.to_string_lossy().into_owned())
}
