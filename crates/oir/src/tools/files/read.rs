use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use serde_json::Value;

use super::path::resolve_path;
use super::read_window::{
    self, MAX_RESPONSE_CHARS, format_success, render_line, response_truncation_marker,
    truncate_line,
};
use super::write::list_dir;
use super::{DOCUMENT_EXTS, MAX_FILE_BYTES};
use crate::tools::{ToolCtx, ToolOutput};

const BINARY_PROBE: usize = 8192;

pub(crate) fn read(input: &Value, ctx: &ToolCtx) -> ToolOutput {
    let p = input.get("path").and_then(Value::as_str).unwrap_or("");
    if p.is_empty() {
        return ToolOutput::err("path is required");
    }
    let abs = resolve_path(&ctx.cwd, p);
    let meta = match std::fs::metadata(&abs) {
        Ok(meta) => meta,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    if meta.is_dir() {
        return list_dir(p, &abs);
    }
    let size = meta.len();
    if size > MAX_FILE_BYTES {
        let tenths = size.saturating_mul(10) / 1_048_576;
        return ToolOutput::err(format!(
            "{p} is too large ({}.{} MB; limit {} MB); not shown",
            tenths / 10,
            tenths % 10,
            MAX_FILE_BYTES / (1024 * 1024)
        ));
    }
    let ext = abs
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.rsplit('.').next())
        .unwrap_or("")
        .to_ascii_lowercase();
    if DOCUMENT_EXTS.contains(&ext.as_str()) {
        return ToolOutput::err(format!("{p} is a document file (.{ext}); not shown"));
    }
    let mut file = match File::open(&abs) {
        Ok(file) => file,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    let mut probe = [0u8; BINARY_PROBE];
    let mut probe_len = 0usize;
    while probe_len < probe.len() {
        match file.read(&mut probe[probe_len..]) {
            Ok(0) => break,
            Ok(n) => probe_len += n,
            Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
        }
    }
    // An image file is not text (OIR-108): point at media_read instead of
    // sending a block from here. Sniffing decides; the NUL probe below stays
    // for plain binaries.
    if super::image::sniff(&probe[..probe_len]).is_some() {
        return ToolOutput::err(format!("{p} is an image file; use media_read"));
    }
    if probe[..probe_len].contains(&0) {
        return ToolOutput::err(format!(
            "{p} looks like a binary file ({size} bytes); not shown"
        ));
    }

    let (start_line, end_line) = read_window::normalize(
        input.get("start_line").and_then(Value::as_i64),
        input.get("end_line").and_then(Value::as_i64),
    );
    let total_lines = match count_lines(&abs) {
        Ok(total) => total,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    if size == 0 {
        return ToolOutput::ok(format!("{p} (empty)"));
    }
    let start_idx = start_line - 1;
    let clamped_end = read_window::clamp(end_line, total_lines);
    let width = read_window::width(clamped_end.max(start_idx + 1));
    let window = match collect_window(&abs, start_idx, clamped_end, width) {
        Ok(window) => window,
        Err(err) => return ToolOutput::err(format!("cannot read {p}: {err}")),
    };
    if window.lines.is_empty() {
        return ToolOutput::ok(format!("{p} (empty)"));
    }
    let last_line = start_idx + window.lines.len();
    let mut out = format_success(
        p,
        start_line,
        last_line,
        &window.lines.join("\n"),
        total_lines,
    );
    if let Some(at) = window.truncated_at {
        out.push('\n');
        out.push_str(&response_truncation_marker(at, total_lines));
    }
    ToolOutput::ok(out)
}

/// Count lines the way agent-engine does: one trailing newline does not open
/// an extra empty line; a file without a trailing newline still has its last
/// partial line. Each `read_until` yields at most one line.
fn count_lines(path: &Path) -> std::io::Result<usize> {
    let mut reader = BufReader::with_capacity(64 * 1024, File::open(path)?);
    let mut buf = Vec::new();
    let mut lines = 0usize;
    loop {
        buf.clear();
        if reader.read_until(b'\n', &mut buf)? == 0 {
            return Ok(lines);
        }
        lines += 1;
    }
}

struct Window {
    lines: Vec<String>,
    truncated_at: Option<usize>,
}

fn collect_window(
    path: &Path,
    start_idx: usize,
    clamped_end: usize,
    width: usize,
) -> std::io::Result<Window> {
    let mut lines = Vec::new();
    let mut length = 0usize;
    let mut truncated_at = None;
    if clamped_end <= start_idx {
        return Ok(Window {
            lines,
            truncated_at,
        });
    }
    let mut reader = BufReader::with_capacity(64 * 1024, File::open(path)?);
    let mut buf = Vec::new();
    let mut idx = 0usize;
    loop {
        buf.clear();
        let n = reader.read_until(b'\n', &mut buf)?;
        if n == 0 {
            break;
        }
        if buf.last() == Some(&b'\n') {
            buf.pop();
        }
        if buf.last() == Some(&b'\r') {
            buf.pop();
        }
        if idx >= start_idx && idx < clamped_end {
            let line = String::from_utf8_lossy(&buf);
            let rendered = render_line(idx + 1, &truncate_line(&line), width);
            if !lines.is_empty() && length + rendered.len() + 1 > MAX_RESPONSE_CHARS {
                truncated_at = Some(idx);
                break;
            }
            length += rendered.len() + 1;
            lines.push(rendered);
        }
        idx += 1;
        if idx >= clamped_end {
            break;
        }
    }
    Ok(Window {
        lines,
        truncated_at,
    })
}
