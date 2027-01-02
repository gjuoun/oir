//! Model-projection retention (OIR-220): the store keeps every tool_result
//! payload whole, while the request-time projection shows oversized results
//! as a bounded head/tail preview plus a reference to a retained file that
//! holds the full text. One pure helper shared by the message builder,
//! compaction requests and token estimation keeps them byte-consistent.

use std::path::PathBuf;

use crate::tools::{ToolCtx, preview, retain_policy, sanitize_tool_name, spill_note};

/// Content longer than this many bytes is previewed in the projection;
/// at or below the threshold it stays whole.
pub(crate) const RETAIN_THRESHOLD: usize = 4096;

/// Where retained full tool outputs are materialized (data_dir or the
/// temp-dir fallback, plus the session id when present).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetainCtx {
    pub data_dir: Option<PathBuf>,
    pub session: Option<String>,
}

impl From<&ToolCtx> for RetainCtx {
    fn from(ctx: &ToolCtx) -> Self {
        Self {
            data_dir: ctx.data_dir.clone(),
            session: ctx.session.clone(),
        }
    }
}

fn stable_hash(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Deterministic retained-file path for one tool result: the event id when
/// the store assigned one, a stable content hash for id-less fixtures.
pub fn retained_path(tool: &str, content: &str, event_id: i64, ctx: &RetainCtx) -> PathBuf {
    let base = ctx
        .data_dir
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("oir"));
    let mut dir = base.join("tool-output");
    if let Some(session) = &ctx.session {
        dir = dir.join(session);
    }
    let name = sanitize_tool_name(tool);
    let id = if event_id > 0 {
        event_id.to_string()
    } else {
        format!("{:016x}", stable_hash(content.as_bytes()))
    };
    dir.join(format!("retained-{name}-{id}.txt"))
}

/// Ensure the retained file holding the full content exists (best effort).
/// A complete file (a regular file of the exact expected length) is left
/// untouched; a missing, partial or truncated file is rewritten atomically
/// via a same-directory temp file + rename so a crashed write can never keep
/// a truncated copy forever.
pub fn materialize(tool: &str, content: &str, event_id: i64, ctx: &RetainCtx) -> Option<PathBuf> {
    let path = retained_path(tool, content, event_id, ctx);
    let complete =
        std::fs::metadata(&path).is_ok_and(|m| m.is_file() && m.len() == content.len() as u64);
    if complete {
        return Some(path);
    }
    let dir = path.parent()?;
    std::fs::create_dir_all(dir).ok()?;
    let name = path.file_name()?.to_string_lossy();
    let tmp = dir.join(format!(".{name}.tmp-{}", std::process::id()));
    std::fs::write(&tmp, content.as_bytes()).ok()?;
    if std::fs::rename(&tmp, &path).is_err() {
        let _ = std::fs::remove_file(&tmp);
        return None;
    }
    Some(path)
}

/// The model-bound projection of one tool result's content: unchanged at or
/// below the threshold, otherwise a head/tail preview plus the spill note.
/// With a context the full text is materialized and referenced; without one
/// (or if materialization fails) the preview carries no path.
pub fn project(tool: &str, content: &str, event_id: i64, ctx: Option<&RetainCtx>) -> String {
    if content.len() <= RETAIN_THRESHOLD {
        return content.to_owned();
    }
    let policy = retain_policy(tool);
    let (preview, total_lines) = preview(content, policy.head, policy.tail);
    let path = ctx.and_then(|ctx| materialize(tool, content, event_id, ctx));
    let note = spill_note(content.len(), total_lines, path.as_deref(), policy.hint);
    format!("{preview}\n{note}")
}

/// Byte length of the projection without any file I/O, so token estimates
/// agree with the projected request content.
pub fn projected_len(tool: &str, content: &str, event_id: i64, ctx: Option<&RetainCtx>) -> usize {
    if content.len() <= RETAIN_THRESHOLD {
        return content.len();
    }
    let policy = retain_policy(tool);
    let (preview, total_lines) = preview(content, policy.head, policy.tail);
    let note_len = match ctx {
        Some(ctx) => {
            let path = retained_path(tool, content, event_id, ctx);
            spill_note(content.len(), total_lines, Some(&path), policy.hint).len()
        }
        None => spill_note(content.len(), total_lines, None, policy.hint).len(),
    };
    preview.len() + 1 + note_len
}
